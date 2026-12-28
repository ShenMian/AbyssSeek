use std::collections::HashMap;

use nsh_core::platform::Locale;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::branches::normalize_session;
use super::types::{DEFAULT_MODEL, Message, ReplyBlock, Session};

pub const MAX_HISTORY_SEARCH_QUERY_CHARS: usize = 256;
pub const HISTORY_SEARCH_PAGE_SIZE: usize = 20;
const SNIPPET_MAX_CHARS: usize = 160;
const SNIPPET_CONTEXT_BEFORE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchDocumentKind {
    Title,
    Message,
}

impl SearchDocumentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Message => "message",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "title" => Some(Self::Title),
            "message" => Some(Self::Message),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchRole {
    User,
    Assistant,
}

impl SearchRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchFile {
    pub id: String,
    pub name: String,
    pub is_image: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDocument {
    pub key: String,
    pub session_id: String,
    pub message_id: Option<String>,
    pub kind: SearchDocumentKind,
    pub role: Option<SearchRole>,
    pub parent_message_id: Option<String>,
    pub timestamp: i64,
    pub model_type: Option<String>,
    pub title: String,
    pub content: String,
    pub files: Vec<SearchFile>,
    pub branch_index: u32,
    pub total_branches: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSegment {
    pub text: String,
    pub highlighted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResult {
    pub key: String,
    pub session_id: String,
    pub message_id: Option<String>,
    pub parent_message_id: Option<String>,
    pub role: Option<SearchRole>,
    pub title: Vec<SearchSegment>,
    pub timestamp: i64,
    pub seq_id: String,
    pub model_type: Option<String>,
    pub content: Option<Vec<SearchSegment>>,
    pub files: Vec<SearchFile>,
    pub branch_index: u32,
    pub total_branches: u32,
    pub is_title: bool,
}

impl SearchResult {
    pub fn title_plain(&self) -> String {
        self.title.iter().map(|segment| segment.text.as_str()).collect()
    }

    pub fn content_plain(&self) -> String {
        self.content
            .as_ref()
            .map(|segments| {
                segments
                    .iter()
                    .map(|segment| segment.text.as_str())
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchCloseReason {
    #[default]
    Success,
    Error,
    InvalidQuery,
    Timeout,
    RateLimited,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistorySearchPage {
    pub items: Vec<SearchResult>,
    pub queried_seq_id: String,
    pub has_more: bool,
    pub close_reason: SearchCloseReason,
}

pub fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    if text.is_ascii() {
        for byte in text.bytes() {
            out.push(byte.to_ascii_lowercase() as char);
        }
        return out;
    }
    let mut buf = [0u8; 4];
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let encoded = c.encode_utf8(&mut buf);
        for n in encoded.nfkc() {
            for lower in n.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

pub fn query_terms(query: &str) -> Option<Vec<String>> {
    if query.chars().count() > MAX_HISTORY_SEARCH_QUERY_CHARS {
        return None;
    }
    let mut terms = Vec::new();
    for part in query.split_whitespace() {
        let normalized = normalize_text(part);
        if !normalized.is_empty() && !terms.contains(&normalized) {
            terms.push(normalized);
        }
    }
    (!terms.is_empty()).then_some(terms)
}

fn normalized_chars(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut chars = Vec::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len());
    let mut buf = [0u8; 4];
    for (index, c) in text.chars().enumerate() {
        if c.is_ascii() {
            chars.push(c.to_ascii_lowercase());
            map.push(index);
            continue;
        }
        let encoded = c.encode_utf8(&mut buf);
        for n in encoded.nfkc() {
            for lower in n.to_lowercase() {
                chars.push(lower);
                map.push(index);
            }
        }
    }
    (chars, map)
}

fn term_occurrences(
    haystack: &[char],
    map: &[usize],
    needle: &[char],
) -> Vec<(usize, usize)> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut index = 0;
    while index + needle.len() <= haystack.len() {
        if haystack[index..index + needle.len()] == *needle {
            let start = map[index];
            let end = map[index + needle.len() - 1] + 1;
            ranges.push((start, end));
            index += needle.len();
        } else {
            index += 1;
        }
    }
    ranges
}

fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
            continue;
        }
        merged.push((start, end));
    }
    merged
}

fn term_chars(terms: &[String]) -> Vec<Vec<char>> {
    terms.iter().map(|term| term.chars().collect()).collect()
}

fn collect_ranges_with_chars(text: &str, terms: &[Vec<char>]) -> (Vec<(usize, usize)>, bool) {
    let (chars, map) = normalized_chars(text);
    let mut ranges = Vec::new();
    let mut all_found = !terms.is_empty();
    for needle in terms {
        let found = term_occurrences(&chars, &map, needle);
        if found.is_empty() {
            all_found = false;
        } else {
            ranges.extend(found);
        }
    }
    (merge_ranges(ranges), all_found)
}

#[cfg(test)]
fn collect_ranges(text: &str, terms: &[String]) -> (Vec<(usize, usize)>, bool) {
    let terms = term_chars(terms);
    collect_ranges_with_chars(text, &terms)
}

#[cfg(test)]
pub fn match_ranges(text: &str, terms: &[String]) -> Option<Vec<(usize, usize)>> {
    let (ranges, all_found) = collect_ranges(text, terms);
    all_found.then_some(ranges)
}

fn match_ranges_with_chars(text: &str, terms: &[Vec<char>]) -> Option<Vec<(usize, usize)>> {
    let (ranges, all_found) = collect_ranges_with_chars(text, terms);
    all_found.then_some(ranges)
}

fn push_segment(segments: &mut Vec<SearchSegment>, text: &str, highlighted: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut()
        && last.highlighted == highlighted
    {
        last.text.push_str(text);
        return;
    }
    segments.push(SearchSegment {
        text: text.to_owned(),
        highlighted,
    });
}

fn ranges_mask(len: usize, ranges: &[(usize, usize)]) -> Vec<bool> {
    let mut mask = vec![false; len];
    for &(start, end) in ranges {
        for item in mask.iter_mut().take(end.min(len)).skip(start) {
            *item = true;
        }
    }
    mask
}

fn segments_from_chars(chars: &[char], mask: &[bool]) -> Vec<SearchSegment> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut highlighted = false;
    for (index, &c) in chars.iter().enumerate() {
        let next = mask.get(index).copied().unwrap_or(false);
        if !current.is_empty() && next != highlighted {
            push_segment(&mut segments, &current, highlighted);
            current.clear();
        }
        highlighted = next;
        current.push(c);
    }
    push_segment(&mut segments, &current, highlighted);
    segments
}

fn highlight_segments_from_ranges(text: &str, ranges: &[(usize, usize)]) -> Vec<SearchSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mask = ranges_mask(chars.len(), ranges);
    segments_from_chars(&chars, &mask)
}

fn highlight_segments_with_chars(text: &str, terms: &[Vec<char>]) -> Vec<SearchSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    let (ranges, _) = collect_ranges_with_chars(text, terms);
    highlight_segments_from_ranges(text, &ranges)
}

#[cfg(test)]
pub fn highlight_segments(text: &str, terms: &[String]) -> Vec<SearchSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    let (ranges, _) = collect_ranges(text, terms);
    highlight_segments_from_ranges(text, &ranges)
}

fn display_chars(text: &str) -> Vec<(char, usize)> {
    let mut chars = Vec::new();
    let mut previous_whitespace = false;
    for (index, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            if !previous_whitespace && !chars.is_empty() {
                chars.push((' ', index));
            }
            previous_whitespace = true;
        } else {
            chars.push((c, index));
            previous_whitespace = false;
        }
    }
    while chars.last().is_some_and(|(c, _)| *c == ' ') {
        chars.pop();
    }
    chars
}

fn snippet_from_ranges(
    text: &str,
    ranges: &[(usize, usize)],
    max_chars: usize,
) -> Vec<SearchSegment> {
    let chars = display_chars(text);
    if chars.is_empty() {
        return Vec::new();
    }
    let in_range = |orig_index: usize| {
        let index = ranges.partition_point(|&(_, end)| end <= orig_index);
        ranges
            .get(index)
            .is_some_and(|&(start, end)| orig_index >= start && orig_index < end)
    };
    let first_match = chars
        .iter()
        .position(|&(_, original)| in_range(original))
        .unwrap_or(0);
    let max_chars = max_chars.max(16);
    let context_before = SNIPPET_CONTEXT_BEFORE.min(max_chars.saturating_sub(8));
    let mut start = first_match.saturating_sub(context_before);
    let end = (start + max_chars).min(chars.len());
    if end - start < max_chars {
        start = end.saturating_sub(max_chars);
    }
    let mut segments = Vec::new();
    if start > 0 {
        push_segment(&mut segments, "…", false);
    }
    let mut current = String::new();
    let mut highlighted = false;
    for &(c, original) in &chars[start..end] {
        let next = in_range(original);
        if !current.is_empty() && next != highlighted {
            push_segment(&mut segments, &current, highlighted);
            current.clear();
        }
        highlighted = next;
        current.push(c);
    }
    push_segment(&mut segments, &current, highlighted);
    if end < chars.len() {
        push_segment(&mut segments, "…", false);
    }
    segments
}

#[cfg(test)]
pub fn snippet_segments(text: &str, terms: &[String], max_chars: usize) -> Option<Vec<SearchSegment>> {
    let ranges = match_ranges(text, terms)?;
    Some(snippet_from_ranges(text, &ranges, max_chars))
}

pub fn build_session_documents(session: &Session) -> Vec<SearchDocument> {
    let normalized = (session.root_message_id.is_none() && !session.messages.is_empty())
        .then(|| normalize_session(session.clone()));
    let session = normalized.as_ref().unwrap_or(session);
    let mut documents = Vec::with_capacity(session.messages.len() + 1);
    documents.push(SearchDocument {
        key: format!("title:{}", session.id),
        session_id: session.id.clone(),
        message_id: None,
        kind: SearchDocumentKind::Title,
        role: None,
        parent_message_id: None,
        timestamp: session.updated_at,
        model_type: None,
        title: session.title.clone(),
        content: String::new(),
        files: Vec::new(),
        branch_index: 0,
        total_branches: 0,
    });

    let mut branch_info = vec![(1_u32, 1_u32); session.messages.len()];
    let mut groups: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for (index, message) in session.messages.iter().enumerate() {
        groups.entry(message.parent_id()).or_default().push(index);
    }
    for group in groups.values() {
        let total = group.len() as u32;
        for (position, &index) in group.iter().enumerate() {
            branch_info[index] = (position as u32 + 1, total);
        }
    }

    for (index, message) in session.messages.iter().enumerate() {
        let (content, role, model_type, files) = match message {
            Message::User(user) => (
                user.content.clone(),
                SearchRole::User,
                None,
                user.files
                    .iter()
                    .map(|file| SearchFile {
                        id: file.id.clone(),
                        name: file.name.clone(),
                        is_image: file.is_image,
                    })
                    .collect(),
            ),
            Message::Assistant(assistant) => {
                let mut texts = Vec::new();
                for block in &assistant.blocks {
                    if let ReplyBlock::Text {
                        text,
                        is_template: false,
                        ..
                    } = block
                        && !text.is_empty()
                    {
                        texts.push(text.as_str());
                    }
                }
                (
                    texts.join("\n\n"),
                    SearchRole::Assistant,
                    Some(assistant.model.unwrap_or(DEFAULT_MODEL).as_str().to_owned()),
                    Vec::new(),
                )
            }
        };
        if content.trim().is_empty() {
            continue;
        }
        let (branch_index, total_branches) = branch_info[index];
        documents.push(SearchDocument {
            key: format!("message:{}:{}", session.id, message.id()),
            session_id: session.id.clone(),
            message_id: Some(message.id().to_owned()),
            kind: SearchDocumentKind::Message,
            role: Some(role),
            parent_message_id: message.parent_id().map(str::to_owned),
            timestamp: message.created_at(),
            model_type,
            title: session.title.clone(),
            content,
            files,
            branch_index,
            total_branches,
        });
    }
    documents
}

fn build_result(
    document: &SearchDocument,
    title: Vec<SearchSegment>,
    content: Option<Vec<SearchSegment>>,
) -> SearchResult {
    let is_title = document.kind == SearchDocumentKind::Title;
    SearchResult {
        key: document.key.clone(),
        session_id: document.session_id.clone(),
        message_id: if is_title {
            None
        } else {
            document.message_id.clone()
        },
        parent_message_id: if is_title {
            None
        } else {
            document.parent_message_id.clone()
        },
        role: if is_title { None } else { document.role },
        title,
        timestamp: document.timestamp,
        seq_id: String::new(),
        model_type: if is_title {
            None
        } else {
            document.model_type.clone()
        },
        content,
        files: if is_title {
            Vec::new()
        } else {
            document.files.clone()
        },
        branch_index: if is_title { 0 } else { document.branch_index },
        total_branches: if is_title { 0 } else { document.total_branches },
        is_title,
    }
}

fn build_result_for_document(
    document: &SearchDocument,
    terms: &[Vec<char>],
) -> Option<SearchResult> {
    match document.kind {
        SearchDocumentKind::Title => {
            let ranges = match_ranges_with_chars(&document.title, terms)?;
            let title = highlight_segments_from_ranges(&document.title, &ranges);
            Some(build_result(document, title, None))
        }
        SearchDocumentKind::Message => {
            let ranges = match_ranges_with_chars(&document.content, terms)?;
            let content = snippet_from_ranges(&document.content, &ranges, SNIPPET_MAX_CHARS);
            let title = highlight_segments_with_chars(&document.title, terms);
            Some(build_result(document, title, Some(content)))
        }
    }
}

fn build_page_items<'a>(
    documents: impl Iterator<Item = &'a SearchDocument>,
    terms: &[Vec<char>],
    total: usize,
    start: usize,
) -> Vec<SearchResult> {
    let mut items = Vec::new();
    for (offset, document) in documents.enumerate() {
        if let Some(mut result) = build_result_for_document(document, terms) {
            result.seq_id = total.saturating_sub(start + offset).to_string();
            items.push(result);
        }
    }
    items
}

fn success_page(items: Vec<SearchResult>, total: usize, start: usize) -> HistorySearchPage {
    let end = start.saturating_add(items.len()).min(total);
    let has_more = end < total && !items.is_empty();
    let queried_seq_id = if has_more {
        items
            .last()
            .map(|item| item.seq_id.clone())
            .unwrap_or_else(|| "0".to_owned())
    } else {
        "0".to_owned()
    };
    HistorySearchPage {
        items,
        queried_seq_id,
        has_more,
        close_reason: SearchCloseReason::Success,
    }
}

fn invalid_query_page() -> HistorySearchPage {
    HistorySearchPage {
        close_reason: SearchCloseReason::InvalidQuery,
        queried_seq_id: "0".to_owned(),
        ..HistorySearchPage::default()
    }
}

pub(crate) fn page_from_documents(
    documents: &[SearchDocument],
    query: &str,
    total: usize,
    start: usize,
) -> HistorySearchPage {
    let Some(terms) = query_terms(query) else {
        return invalid_query_page();
    };
    let terms = term_chars(&terms);
    let items = build_page_items(documents.iter(), &terms, total, start);
    success_page(items, total, start)
}

#[cfg(test)]
pub fn search_page(
    documents: &[SearchDocument],
    query: &str,
    before_seq_id: Option<&str>,
    page_size: usize,
) -> HistorySearchPage {
    let Some(terms) = query_terms(query) else {
        return invalid_query_page();
    };
    if page_size == 0 {
        return invalid_query_page();
    }
    let terms = term_chars(&terms);
    let mut matched = Vec::new();
    for document in documents {
        let hit = match document.kind {
            SearchDocumentKind::Title => {
                match_ranges_with_chars(&document.title, &terms).is_some()
            }
            SearchDocumentKind::Message => {
                match_ranges_with_chars(&document.content, &terms).is_some()
            }
        };
        if hit {
            matched.push(document);
        }
    }
    matched.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.key.cmp(&b.key))
    });
    let total = matched.len();
    if total == 0 {
        return success_page(Vec::new(), 0, 0);
    }
    let start = match before_seq_id {
        None | Some("") => 0,
        Some(value) => match value.parse::<u64>() {
            Ok(0) => total,
            Ok(cursor) if cursor as usize > total => 0,
            Ok(cursor) => total - cursor as usize + 1,
            Err(_) => return invalid_query_page(),
        },
    };
    let end = start.saturating_add(page_size).min(total);
    let selected = if start < end {
        &matched[start..end]
    } else {
        &[][..]
    };
    let items = build_page_items(selected.iter().copied(), &terms, total, start);
    success_page(items, total, start)
}

pub fn format_search_time(timestamp_ms: i64, now_ms: i64, locale: Locale) -> String {
    let zoned = super::latest_reminder::local_zoned(timestamp_ms);
    let now_zoned = super::latest_reminder::local_zoned(now_ms);
    let day_diff = super::latest_reminder::local_calendar_day_diff(now_ms, timestamp_ms);
    let zh = locale.language() == "zh";
    if day_diff <= 0 {
        return format!("{:02}:{:02}", zoned.hour(), zoned.minute());
    }
    if day_diff == 1 {
        return crate::translate(locale, "session.history.timeline.label.yesterday");
    }
    if zoned.year() == now_zoned.year() {
        if zh {
            return format!("{}月{}日", zoned.month(), zoned.day());
        }
        return format!("{} {}", month_name(zoned.month()), zoned.day());
    }
    if zh {
        format!("{}年{}月{}日", zoned.year(), zoned.month(), zoned.day())
    } else {
        format!("{} {}, {}", month_name(zoned.month()), zoned.day(), zoned.year())
    }
}

fn month_name(month: i8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{AssistantMessage, FileAttachment, ReplyStatus, UserMessage};

    fn user(id: &str, timestamp: i64, content: &str) -> Message {
        Message::User(UserMessage {
            id: id.into(),
            created_at: timestamp,
            content: content.into(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: None,
        })
    }

    fn assistant(id: &str, timestamp: i64, text: &str, thinking: &str) -> Message {
        let mut blocks = Vec::new();
        if !thinking.is_empty() {
            blocks.push(ReplyBlock::Thinking {
                thinking: thinking.into(),
                signature: None,
                started_at: None,
                ended_at: None,
                elapsed_seconds: None,
            });
        }
        if !text.is_empty() {
            blocks.push(ReplyBlock::Text {
                text: text.into(),
                citations: Vec::new(),
                is_template: false,
            });
        }
        Message::Assistant(AssistantMessage {
            id: id.into(),
            created_at: timestamp,
            status: ReplyStatus::Done,
            blocks,
            ..AssistantMessage::default()
        })
    }

    #[test]
    fn highlights_case_and_unicode_terms() {
        let terms = query_terms("HELLO  World").unwrap();
        let segments = highlight_segments("Hello, world! hello World", &terms);
        assert_eq!(segments.len(), 7);
        assert_eq!(segments[0].text, "Hello");
        assert!(segments[0].highlighted);
        assert_eq!(segments[1].text, ", ");
        assert!(!segments[1].highlighted);
        assert_eq!(segments[2].text, "world");
        assert!(segments[2].highlighted);
        assert_eq!(segments[6].text, "World");
        assert!(segments[6].highlighted);

        let terms = query_terms("中文").unwrap();
        let segments = highlight_segments("搜索中文字段", &terms);
        assert_eq!(segments[0].text, "搜索");
        assert!(!segments[0].highlighted);
        assert_eq!(segments[1].text, "中文");
        assert!(segments[1].highlighted);

        let terms = query_terms("ＦＯＯ").unwrap();
        let segments = highlight_segments("foo bar", &terms);
        assert_eq!(segments[0].text, "foo");
        assert!(segments[0].highlighted);
    }

    #[test]
    fn snippet_centers_on_the_first_match_and_collapses_whitespace() {
        let prefix = "a ".repeat(120);
        let text = format!("{prefix}needle\n\n  extra tail");
        let terms = query_terms("needle").unwrap();
        let segments = snippet_segments(&text, &terms, 48).unwrap();
        let plain: String = segments.iter().map(|segment| segment.text.as_str()).collect();
        assert!(plain.starts_with('…'));
        assert!(plain.contains("needle extra"));
        assert!(segments.iter().any(|segment| segment.highlighted && segment.text == "needle"));
    }

    #[test]
    fn builds_title_and_message_results_with_branch_metadata() {
        let mut session = Session::new("s1", 100);
        session.title = "Rust search".into();
        session.updated_at = 400;
        session.messages.push(Message::User(UserMessage {
            id: "u1".into(),
            created_at: 200,
            content: "How to search Rust".into(),
            files: vec![FileAttachment {
                id: "f1".into(),
                server_id: None,
                image_size_checked: false,
                name: "notes.txt".into(),
                size: 3,
                is_image: false,
                mime_type: "text/plain".into(),
            }],
            parent_id: None,
            selected_child_id: None,
        }));
        session
            .messages
            .push(assistant("a1", 300, "Try a local index", "Use sqlite fts"));
        let docs = build_session_documents(&session);
        assert_eq!(docs.len(), 3);
        let page = search_page(&docs, "rust", None, 20);
        assert_eq!(page.items.len(), 2);
        assert!(page.items[0].is_title);
        assert_eq!(page.items[1].role, Some(SearchRole::User));
        assert_eq!(page.items[1].files[0].name, "notes.txt");
        assert_eq!(page.items[1].branch_index, 1);
        assert_eq!(page.items[1].total_branches, 1);
        assert_eq!(page.items[1].seq_id, "1");

        let think_page = search_page(&docs, "fts", None, 20);
        assert!(think_page.items.is_empty());
        let answer_page = search_page(&docs, "index", None, 20);
        assert_eq!(answer_page.items.len(), 1);
        assert_eq!(answer_page.items[0].message_id.as_deref(), Some("a1"));
    }

    #[test]
    fn paginates_with_a_minimum_sequence_cursor() {
        let mut session = Session::new("s1", 0);
        session.title = "Many messages".into();
        for index in 0..45 {
            session.messages.push(user(
                &format!("u{index}"),
                index as i64 + 1,
                &format!("common token {index}"),
            ));
        }
        let docs = build_session_documents(&session);
        let first = search_page(&docs, "common", None, 20);
        assert_eq!(first.items.len(), 20);
        assert!(first.has_more);
        assert_ne!(first.queried_seq_id, "0");
        assert_eq!(first.items[0].seq_id, "45");
        assert_eq!(first.items.last().unwrap().seq_id, "26");
        assert_eq!(first.queried_seq_id, "26");

        let second = search_page(&docs, "common", Some(&first.queried_seq_id), 20);
        assert_eq!(second.items.len(), 20);
        assert_eq!(second.items[0].seq_id, "25");
        assert_eq!(second.queried_seq_id, "6");
        assert!(second.has_more);

        let third = search_page(&docs, "common", Some(&second.queried_seq_id), 20);
        assert_eq!(third.items.len(), 5);
        assert_eq!(third.queried_seq_id, "0");
        assert!(!third.has_more);

        let invalid = search_page(&docs, "   ", None, 20);
        assert_eq!(invalid.close_reason, SearchCloseReason::InvalidQuery);
        assert!(invalid.items.is_empty());
    }

    #[test]
    fn invalid_query_is_reported() {
        let docs = Vec::new();
        assert_eq!(
            search_page(&docs, "", None, 20).close_reason,
            SearchCloseReason::InvalidQuery
        );
        assert_eq!(
            search_page(&docs, &"x".repeat(MAX_HISTORY_SEARCH_QUERY_CHARS + 1), None, 20)
                .close_reason,
            SearchCloseReason::InvalidQuery
        );
        let valid = search_page(&docs, "abc", None, 20);
        assert_eq!(valid.close_reason, SearchCloseReason::Success);
        assert_eq!(valid.queried_seq_id, "0");
    }

    #[test]
    fn formats_relative_search_timestamps() {
        let now = 1_700_000_000_000_i64;
        let same_day = format_search_time(now, now, Locale::EN_US);
        assert_eq!(same_day.len(), 5);
        assert!(same_day.contains(':'));
        let yesterday = format_search_time(now - 86_400_000, now, Locale::EN_US);
        assert!(!yesterday.is_empty());
    }

    #[test]
    fn normalizes_text_and_deduplicates_query_terms() {
        assert_eq!(normalize_text("CAFÉ"), "café");
        assert_eq!(normalize_text("ＦＯＯ ﬁle"), "foo file");
        assert_eq!(
            query_terms(" Rust  rust\tSEARCH\nＦＯＯ ").unwrap(),
            vec!["rust", "search", "foo"]
        );
        assert_eq!(query_terms("   \t\n"), None);
        assert_eq!(
            query_terms(&"x".repeat(MAX_HISTORY_SEARCH_QUERY_CHARS + 1)),
            None
        );
        assert!(query_terms(&"x".repeat(MAX_HISTORY_SEARCH_QUERY_CHARS)).is_some());
    }

    #[test]
    fn merges_overlapping_match_ranges_and_handles_misses() {
        let terms = vec!["ab".to_owned(), "bc".to_owned()];
        assert_eq!(match_ranges("abc", &terms), Some(vec![(0, 3)]));
        assert_eq!(
            match_ranges("xabcy", &terms),
            Some(vec![(1, 4)])
        );
        assert_eq!(match_ranges("none", &terms), None);
        assert_eq!(match_ranges("abc", &[]), None);

        assert!(highlight_segments("", &terms).is_empty());
        let segments = highlight_segments("none here", &terms);
        assert_eq!(segments.len(), 1);
        assert!(!segments[0].highlighted);
        assert_eq!(segments[0].text, "none here");

        assert!(snippet_segments("no match", &terms, 20).is_none());
        let segments = snippet_segments("abc", &terms, 4).unwrap();
        let plain: String = segments.iter().map(|segment| segment.text.as_str()).collect();
        assert_eq!(plain, "abc");
    }
}
