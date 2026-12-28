use std::collections::{HashMap, HashSet};

use nsh_core::platform::Locale;
use super::types::{
    AssistantMessage, ReplyBlock, ServerToolInput, ServerToolKind, TextCitation, WebFetchContent,
    WebFetchToolResultBlock, WebSearchItem, WebSearchToolResultBlock,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    pub title: String,
    pub site_name: String,
    pub published_at: Option<String>,
    pub snippet: Option<String>,
    pub site_icon: Option<String>,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Wip,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchStep {
    pub key: String,
    pub kind: ServerToolKind,
    pub queries: Vec<String>,
    pub results: Vec<Source>,
    pub status: ToolStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageItem {
    pub id: String,
    pub url: Option<String>,
    pub title: String,
    pub status: ToolStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenStep {
    pub pages: Vec<PageItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindItem {
    pub id: String,
    pub pattern: String,
    pub status: ToolStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindStep {
    pub patterns: Vec<FindItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadLinkStep {
    pub links: Vec<PageItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThinkingStep {
    pub key: String,
    pub blocks: Vec<crate::domain::types::ReplyBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreambleStep {
    pub key: String,
    pub markdown: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Search(SearchStep),
    Open(OpenStep),
    Find(FindStep),
    ReadLink(ReadLinkStep),
    Thinking(ThinkingStep),
    Text(PreambleStep),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplyView {
    pub steps: Vec<Step>,
    pub answer_markdown: Option<String>,
    pub answer_text: Option<String>,
    pub sources: Vec<Source>,
    pub search_results: Vec<Source>,
}

pub fn is_web_url(value: &str) -> bool {
    url::Url::parse(value)
        .map(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .unwrap_or(false)
}

pub fn get_site_name(value: &str) -> String {
    url::Url::parse(value)
        .ok()
        .and_then(|url| url.host_str().map(|host| host.trim_start_matches("www.").to_owned()))
        .unwrap_or_default()
}

struct SourceRegistry {
    list: Vec<Source>,
    by_url: HashMap<String, usize>,
}

impl SourceRegistry {
    fn new() -> Self {
        Self {
            list: Vec::new(),
            by_url: HashMap::new(),
        }
    }

    fn add(
        &mut self,
        url: &str,
        title: Option<&str>,
        published_at: Option<&str>,
        metadata: Option<&WebSearchItem>,
    ) -> Option<usize> {
        if !is_web_url(url) {
            return None;
        }
        let (site_name_meta, snippet, site_icon) = match metadata {
            Some(WebSearchItem::Result {
                site_name,
                snippet,
                site_icon,
                ..
            }) => (
                site_name.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                snippet.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                site_icon.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            ),
            _ => (None, None, None),
        };
        let site_name = site_name_meta
            .map(str::to_owned)
            .unwrap_or_else(|| get_site_name(url));
        let title = title.filter(|t| !t.is_empty()).unwrap_or(url);
        if let Some(&index) = self.by_url.get(url) {
            let existing = &mut self.list[index];
            if existing.title == url && title != url {
                existing.title = title.to_owned();
            }
            if existing.site_name == get_site_name(url) && site_name_meta.is_some() {
                existing.site_name = site_name;
            }
            if existing.published_at.is_none() {
                existing.published_at = published_at.map(str::to_owned);
            }
            if existing.snippet.is_none() {
                existing.snippet = snippet.map(str::to_owned);
            }
            if existing.site_icon.is_none() {
                existing.site_icon = site_icon.map(str::to_owned);
            }
            return Some(index);
        }
        let index = self.list.len();
        self.list.push(Source {
            url: url.to_owned(),
            title: title.to_owned(),
            site_name,
            published_at: published_at.map(str::to_owned),
            snippet: snippet.map(str::to_owned),
            site_icon: site_icon.map(str::to_owned),
            index: index + 1,
        });
        self.by_url.insert(url.to_owned(), index);
        Some(index)
    }
}

fn get_status(result: Option<&ReplyBlock>, streaming: bool) -> ToolStatus {
    let Some(result) = result else {
        return if streaming {
            ToolStatus::Wip
        } else {
            ToolStatus::Failed
        };
    };
    match result {
        ReplyBlock::WebSearchToolResult(search) => {
            if search
                .content
                .iter()
                .any(|item| matches!(item, WebSearchItem::Error { .. }))
            {
                ToolStatus::Failed
            } else {
                ToolStatus::Done
            }
        }
        ReplyBlock::WebFetchToolResult(fetch) => match fetch.content {
            WebFetchContent::Result { .. } => ToolStatus::Done,
            WebFetchContent::Error { .. } => ToolStatus::Failed,
        },
        _ => ToolStatus::Failed,
    }
}

fn merge_status(statuses: &[ToolStatus]) -> ToolStatus {
    if statuses.contains(&ToolStatus::Wip) {
        ToolStatus::Wip
    } else if statuses.iter().all(|s| *s == ToolStatus::Failed) {
        ToolStatus::Failed
    } else {
        ToolStatus::Done
    }
}

fn join_text_blocks(
    blocks: &[(usize, &str, &[TextCitation])],
    registry: &mut SourceRegistry,
) -> (String, String) {
    let mut markdown = String::new();
    let mut text = String::new();
    for &(_, block, citations) in blocks {
        text.push_str(block);
        let mut indexes = Vec::new();
        for citation in citations {
            if let Some(source) = registry.add(
                &citation.url,
                citation.title.as_deref(),
                None,
                None,
            )
                && !indexes.contains(&source) {
                    indexes.push(source);
                }
        }
        let body = if indexes.is_empty() {
            block
        } else {
            block.trim_end()
        };
        markdown.push_str(body);
        for index in indexes {
            markdown.push_str(&format!("[citation:{}]", index + 1));
        }
        markdown.push_str(&block[body.len()..]);
    }
    (markdown, text)
}

pub fn build_reply_view(reply: &AssistantMessage, streaming: bool) -> ReplyView {
    let mut results: HashMap<&str, &ReplyBlock> = HashMap::new();
    for block in &reply.blocks {
        match block {
            ReplyBlock::WebSearchToolResult(result) => {
                results.insert(result.tool_use_id.as_str(), block);
            }
            ReplyBlock::WebFetchToolResult(result) => {
                results.insert(result.tool_use_id.as_str(), block);
            }
            _ => {}
        }
    }
    let mut registry = SourceRegistry::new();
    let mut search_results = Vec::new();
    let mut search_result_indexes = HashSet::new();
    let mut steps: Vec<Step> = Vec::new();

    for block in &reply.blocks {
        let ReplyBlock::ServerToolUse(tool) = block else {
            continue;
        };
        let result = results.get(tool.id.as_str()).copied();
        match result {
            Some(ReplyBlock::WebSearchToolResult(WebSearchToolResultBlock {
                content, ..
            })) => {
                for item in content {
                    if let WebSearchItem::Result { url, title, page_age, .. } = item
                        && let Some(index) =
                            registry.add(url, Some(title), page_age.as_deref(), Some(item))
                            && search_result_indexes.insert(index) {
                                search_results.push(index);
                            }
                }
            }
            Some(ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                kind: ServerToolKind::DeepSearch,
                content: WebFetchContent::Result { url, title, published_at, .. },
                ..
            })) => {
                registry.add(url, title.as_deref(), published_at.as_deref(), None);
            }
            _ => {}
        }
    }

    let mut merged_search: HashMap<ServerToolKind, usize> = HashMap::new();
    let mut merged_thinking: Option<usize> = None;
    let mut pending_text: Vec<(usize, &str, &[TextCitation])> = Vec::new();

    for (index, block) in reply.blocks.iter().enumerate() {
        if let ReplyBlock::Text {
            is_template: true, ..
        } = block
        {
            continue;
        }
        if !matches!(block, ReplyBlock::Thinking { .. }) {
            merged_thinking = None;
        }
        match block {
            ReplyBlock::Text {
                text, citations, ..
            } => {
                pending_text.push((index, text.as_str(), citations.as_slice()));
                continue;
            }
            ReplyBlock::Thinking { thinking, .. } => {
                if let Some(step_index) = merged_thinking {
                    if let Some(Step::Thinking(step)) = steps.get_mut(step_index) {
                        step.blocks.push(block.clone());
                    }
                } else if !thinking.is_empty() {
                    flush_preamble(&mut pending_text, &mut registry, &mut steps);
                    steps.push(Step::Thinking(ThinkingStep {
                        key: format!("thinking-{index}"),
                        blocks: vec![block.clone()],
                    }));
                    merged_thinking = Some(steps.len() - 1);
                }
                continue;
            }
            ReplyBlock::ServerToolUse(tool) => {
                let result = results.get(tool.id.as_str()).copied();
                if let ServerToolInput::ReadLink { url } = &tool.input {
                    let fetched_url = match result {
                        Some(ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                            content: WebFetchContent::Result { url, .. },
                            ..
                        })) => Some(url.as_str()),
                        _ => None,
                    };
                    if url.is_empty() && fetched_url.is_none_or(str::is_empty) {
                        continue;
                    }
                }
                flush_preamble(&mut pending_text, &mut registry, &mut steps);
                let status = get_status(result, streaming);
                let kind = tool.kind;
                match &tool.input {
                    ServerToolInput::Search { queries, .. } => {
                        let mut found = Vec::new();
                        if let Some(ReplyBlock::WebSearchToolResult(search)) = result {
                            for item in &search.content {
                                if let WebSearchItem::Result { url, title, page_age, .. } = item
                                    && let Some(source_index) =
                                        registry.add(url, Some(title), page_age.as_deref(), Some(item))
                                        && !found.contains(&source_index) {
                                            found.push(source_index);
                                        }
                            }
                        }
                        let target = if kind.is_deep_search() {
                            match steps.last() {
                                Some(Step::Search(last)) if last.kind == kind => {
                                    Some(steps.len() - 1)
                                }
                                _ => None,
                            }
                        } else {
                            merged_search.get(&kind).copied()
                        };
                        if let Some(target_index) = target {
                            if let Some(Step::Search(step)) = steps.get_mut(target_index) {
                                step.queries.extend(queries.iter().cloned());
                                for source_index in found {
                                    let source = registry.list[source_index].clone();
                                    if !step.results.iter().any(|s| s.index == source.index) {
                                        step.results.push(source);
                                    }
                                }
                                step.status = merge_status(&[step.status, status]);
                            }
                        } else {
                            let results = found
                                .into_iter()
                                .map(|i| registry.list[i].clone())
                                .collect();
                            steps.push(Step::Search(SearchStep {
                                key: tool.id.clone(),
                                kind,
                                queries: queries.clone(),
                                results,
                                status,
                            }));
                            if !kind.is_deep_search() {
                                merged_search.insert(kind, steps.len() - 1);
                            }
                        }
                    }
                    ServerToolInput::OpenPage { url } => {
                        let (fetched_url, fetched_title) = match result {
                            Some(ReplyBlock::WebFetchToolResult(fetch)) => match &fetch.content {
                                WebFetchContent::Result { url, title, .. } => {
                                    (Some(url.as_str()), title.clone())
                                }
                                WebFetchContent::Error { .. } => (None, None),
                            },
                            _ => (None, None),
                        };
                        let effective_url = if !url.is_empty() {
                            url.as_str()
                        } else {
                            fetched_url.unwrap_or("")
                        };
                        let page = PageItem {
                            id: tool.id.clone(),
                            url: is_web_url(effective_url).then(|| effective_url.to_owned()),
                            title: fetched_title.unwrap_or_else(|| url.clone()),
                            status,
                        };
                        if let Some(Step::Open(open)) = steps.last_mut() {
                            open.pages.push(page);
                        } else {
                            steps.push(Step::Open(OpenStep { pages: vec![page] }));
                        }
                    }
                    ServerToolInput::FindInPage { pattern, .. } => {
                        let item = FindItem {
                            id: tool.id.clone(),
                            pattern: pattern.clone(),
                            status,
                        };
                        if let Some(Step::Find(find)) = steps.last_mut() {
                            find.patterns.push(item);
                        } else {
                            steps.push(Step::Find(FindStep {
                                patterns: vec![item],
                            }));
                        }
                    }
                    ServerToolInput::ReadLink { url } => {
                        if status != ToolStatus::Wip {
                            continue;
                        }
                        let fetched = match result {
                            Some(ReplyBlock::WebFetchToolResult(fetch)) => match &fetch.content {
                                WebFetchContent::Result {
                                    url: fetch_url,
                                    title,
                                    ..
                                } => (Some(fetch_url.as_str()), title.clone()),
                                WebFetchContent::Error { .. } => (None, None),
                            },
                            _ => (None, None),
                        };
                        let effective_url = if !url.is_empty() {
                            url.as_str()
                        } else {
                            fetched.0.unwrap_or("")
                        };
                        let page = PageItem {
                            id: tool.id.clone(),
                            url: is_web_url(effective_url).then(|| effective_url.to_owned()),
                            title: fetched.1.unwrap_or_else(|| url.clone()),
                            status,
                        };
                        if let Some(Step::ReadLink(step)) = steps.last_mut() {
                            step.links.push(page);
                        } else {
                            steps.push(Step::ReadLink(ReadLinkStep { links: vec![page] }));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let (answer_markdown, answer_text) = if pending_text.is_empty() {
        (None, None)
    } else {
        let (markdown, text) = join_text_blocks(&pending_text, &mut registry);
        if text.is_empty() {
            (None, None)
        } else {
            (Some(markdown), Some(text))
        }
    };
    let sources = registry.list;
    let search_results = search_results
        .into_iter()
        .filter_map(|index| sources.get(index).cloned())
        .collect();
    ReplyView {
        steps,
        answer_markdown,
        answer_text,
        sources,
        search_results,
    }
}

fn flush_preamble(
    pending_text: &mut Vec<(usize, &str, &[TextCitation])>,
    registry: &mut SourceRegistry,
    steps: &mut Vec<Step>,
) {
    if pending_text.is_empty() {
        return;
    }
    let first_index = pending_text[0].0;
    let (markdown, _) = join_text_blocks(pending_text, registry);
    if !markdown.trim().is_empty() {
        steps.push(Step::Text(PreambleStep {
            key: format!("text-{first_index}"),
            markdown,
        }));
    }
    pending_text.clear();
}

pub fn get_total_thinking_seconds(steps: &[Step], now: i64) -> Option<i64> {
    let mut total_ms = 0_i64;
    for step in steps {
        let Step::Thinking(thinking) = step else {
            continue;
        };
        for block in &thinking.blocks {
            let ReplyBlock::Thinking {
                elapsed_seconds,
                started_at,
                ended_at,
                ..
            } = block
            else {
                continue;
            };
            if let Some(seconds) = elapsed_seconds {
                total_ms += (seconds * 1000.0) as i64;
                continue;
            }
            let Some(start) = started_at else {
                return None;
            };
            total_ms += ended_at.unwrap_or(now) - start;
        }
    }
    Some(((total_ms as f64 / 1000.0).round() as i64).max(1))
}

pub fn get_area_title(
    locale: Locale,
    view: &ReplyView,
    streaming: bool,
    now: i64,
    has_response: bool,
) -> String {
    if has_response {
        let Some(count) = get_total_thinking_seconds(&view.steps, now) else {
            return crate::translate(locale, "thinking.switch").to_owned();
        };
        let key = if count == 1 {
            "message.think.duration"
        } else {
            "message.think.duration.plural"
        };
        return crate::translate_args(locale, key, &[("count", &count.to_string())]);
    }
    if !streaming {
        return crate::translate(locale, "message.think.stopped").to_owned();
    }
    match view.steps.last() {
        Some(Step::Search(search)) if search.status == ToolStatus::Wip => {
            if search.kind.is_image_search() {
                crate::translate(locale, "image.searching").to_owned()
            } else {
                crate::translate(locale, "deep.search.searching").to_owned()
            }
        }
        Some(Step::Open(open)) if open.pages.iter().any(|p| p.status == ToolStatus::Wip) => {
            crate::translate(locale, "group.title.tool.open").to_owned()
        }
        Some(Step::Find(find)) if find.patterns.iter().any(|p| p.status == ToolStatus::Wip) => {
            crate::translate(locale, "group.title.tool.open").to_owned()
        }
        Some(Step::ReadLink(link))
            if link.links.iter().any(|p| p.status == ToolStatus::Wip) =>
        {
            crate::translate(locale, "reading.link").to_owned()
        }
        _ => crate::translate(locale, "message.thinking").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::ServerToolUseBlock;

    fn text_block(
        text: &str,
        citations: Vec<TextCitation>,
        is_template: bool,
    ) -> ReplyBlock {
        ReplyBlock::Text {
            text: text.to_owned(),
            citations,
            is_template,
        }
    }

    fn thinking_block(thinking: &str, elapsed_seconds: Option<f64>) -> ReplyBlock {
        ReplyBlock::Thinking {
            thinking: thinking.to_owned(),
            signature: None,
            started_at: None,
            ended_at: None,
            elapsed_seconds,
        }
    }

    fn citation(url: &str, title: Option<&str>) -> TextCitation {
        TextCitation {
            url: url.to_owned(),
            title: title.map(str::to_owned),
            cited_text: String::new(),
            encrypted_index: String::new(),
        }
    }

    fn search_use(id: &str, kind: ServerToolKind, query: &str) -> ReplyBlock {
        ReplyBlock::ServerToolUse(ServerToolUseBlock {
            id: id.to_owned(),
            name: "deepseek_web_search".to_owned(),
            input: ServerToolInput::Search {
                query: None,
                queries: vec![query.to_owned()],
            },
            kind,
        })
    }

    fn search_item(url: &str, title: &str) -> WebSearchItem {
        WebSearchItem::Result {
            url: url.to_owned(),
            title: title.to_owned(),
            image_url: None,
            snippet: None,
            site_icon: None,
            site_name: None,
            encrypted_content: String::new(),
            page_age: None,
        }
    }

    fn search_result(
        id: &str,
        kind: ServerToolKind,
        content: Vec<WebSearchItem>,
    ) -> ReplyBlock {
        ReplyBlock::WebSearchToolResult(WebSearchToolResultBlock {
            tool_use_id: id.to_owned(),
            content,
            kind,
        })
    }

    fn tool_use(id: &str, input: ServerToolInput) -> ReplyBlock {
        ReplyBlock::ServerToolUse(ServerToolUseBlock {
            id: id.to_owned(),
            name: "deepseek_read_url".to_owned(),
            input,
            kind: ServerToolKind::ReadLink,
        })
    }

    fn fetch_result(
        id: &str,
        kind: ServerToolKind,
        content: WebFetchContent,
    ) -> ReplyBlock {
        ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
            tool_use_id: id.to_owned(),
            content,
            kind,
            signature: None,
        })
    }

    fn assistant(blocks: Vec<ReplyBlock>) -> AssistantMessage {
        AssistantMessage {
            blocks,
            ..Default::default()
        }
    }

    fn translate(locale: Locale, key: &str) -> String {
        crate::translate(locale, key)
    }

    #[test]
    fn recognizes_web_urls_and_site_names() {
        assert!(is_web_url("https://www.example.com/path"));
        assert!(is_web_url("http://example.com"));
        assert!(!is_web_url("ftp://example.com"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("not a url"));
        assert!(!is_web_url(""));
        assert_eq!(get_site_name("https://www.example.com/path?q=1"), "example.com");
        assert_eq!(get_site_name("http://sub.example.com:8080/"), "sub.example.com");
        assert_eq!(get_site_name("not a url"), "");
    }

    #[test]
    fn builds_text_answer_with_citations() {
        let reply = assistant(vec![
            text_block(
                "Hello ",
                vec![citation("https://a.example", Some("A")), citation("https://a.example", Some("A"))],
                false,
            ),
            text_block(
                "world\n",
                vec![citation("https://b.example", None), citation("not a url", None)],
                false,
            ),
        ]);
        let view = build_reply_view(&reply, false);
        assert!(view.steps.is_empty());
        assert_eq!(
            view.answer_markdown.as_deref(),
            Some("Hello[citation:1] world[citation:2]\n")
        );
        assert_eq!(view.answer_text.as_deref(), Some("Hello world\n"));
        assert_eq!(view.sources.len(), 2);
        assert_eq!(view.sources[0].url, "https://a.example");
        assert_eq!(view.sources[0].title, "A");
        assert_eq!(view.sources[0].index, 1);
        assert_eq!(view.sources[1].url, "https://b.example");
        assert_eq!(view.sources[1].title, "https://b.example");
        assert_eq!(view.sources[1].index, 2);
        assert_eq!(view.search_results, Vec::new());
    }

    #[test]
    fn empties_answer_for_empty_or_template_text() {
        let view = build_reply_view(&assistant(Vec::new()), false);
        assert_eq!(view.answer_markdown, None);
        assert_eq!(view.answer_text, None);
        let view = build_reply_view(
            &assistant(vec![
                text_block("TEMPLATE", Vec::new(), true),
                text_block("", Vec::new(), false),
            ]),
            false,
        );
        assert_eq!(view.answer_text, None);
        assert!(view.steps.is_empty());
    }

    #[test]
    fn skips_templates_and_keeps_preamble_citations() {
        let view = build_reply_view(
            &assistant(vec![
                text_block("Checking ", vec![citation("https://c.example", None)], false),
                text_block("TEMPLATE", Vec::new(), true),
                search_use("t1", ServerToolKind::Search, "rust"),
                search_result(
                    "t1",
                    ServerToolKind::Search,
                    vec![search_item("https://r.example", "R")],
                ),
                text_block("Answer", Vec::new(), false),
            ]),
            false,
        );
        assert_eq!(view.steps.len(), 2);
        match &view.steps[0] {
            Step::Text(preamble) => {
                assert_eq!(preamble.key, "text-0");
                assert_eq!(preamble.markdown, "Checking[citation:2] ");
            }
            other => panic!("unexpected step: {other:?}"),
        }
        match &view.steps[1] {
            Step::Search(search) => {
                assert_eq!(search.key, "t1");
                assert_eq!(search.kind, ServerToolKind::Search);
                assert_eq!(search.queries, vec!["rust"]);
                assert_eq!(search.results.len(), 1);
                assert_eq!(search.results[0].url, "https://r.example");
                assert_eq!(search.results[0].index, 1);
                assert_eq!(search.status, ToolStatus::Done);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        assert_eq!(view.answer_markdown.as_deref(), Some("Answer"));
        assert_eq!(view.answer_text.as_deref(), Some("Answer"));
        let source_urls: Vec<_> = view.sources.iter().map(|source| source.url.as_str()).collect();
        assert_eq!(source_urls, vec!["https://r.example", "https://c.example"]);
        let result_urls: Vec<_> = view
            .search_results
            .iter()
            .map(|source| source.url.as_str())
            .collect();
        assert_eq!(result_urls, vec!["https://r.example"]);
    }

    #[test]
    fn merges_consecutive_thinking_and_splits_after_tools() {
        let view = build_reply_view(
            &assistant(vec![
                thinking_block("", None),
                thinking_block("one", None),
                thinking_block("two", None),
                text_block("Preamble", Vec::new(), false),
                search_use("t1", ServerToolKind::Search, "q"),
                thinking_block("after tool", None),
            ]),
            true,
        );
        assert_eq!(view.steps.len(), 4);
        match &view.steps[0] {
            Step::Thinking(step) => {
                assert_eq!(step.key, "thinking-1");
                assert_eq!(step.blocks.len(), 2);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        assert!(matches!(&view.steps[1], Step::Text(step) if step.markdown == "Preamble"));
        match &view.steps[2] {
            Step::Search(step) => assert_eq!(step.status, ToolStatus::Wip),
            other => panic!("unexpected step: {other:?}"),
        }
        match &view.steps[3] {
            Step::Thinking(step) => {
                assert_eq!(step.key, "thinking-5");
                assert_eq!(step.blocks.len(), 1);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        assert_eq!(view.answer_text, None);
    }

    #[test]
    fn merges_search_steps_and_collects_sources() {
        let view = build_reply_view(
            &assistant(vec![
                search_use("t1", ServerToolKind::Search, "one"),
                search_result(
                    "t1",
                    ServerToolKind::Search,
                    vec![search_item("https://a.example", "A")],
                ),
                search_use("t2", ServerToolKind::Search, "two"),
                search_result(
                    "t2",
                    ServerToolKind::Search,
                    vec![
                        search_item("https://b.example", "B"),
                        search_item("https://a.example", "A again"),
                    ],
                ),
                search_use("t3", ServerToolKind::DeepSearch, "deep one"),
                search_result(
                    "t3",
                    ServerToolKind::DeepSearch,
                    vec![search_item("https://c.example", "C")],
                ),
                search_use("t4", ServerToolKind::DeepSearch, "deep two"),
                search_result(
                    "t4",
                    ServerToolKind::DeepSearch,
                    vec![search_item("https://d.example", "D")],
                ),
            ]),
            false,
        );
        assert_eq!(view.steps.len(), 2);
        match &view.steps[0] {
            Step::Search(step) => {
                assert_eq!(step.key, "t1");
                assert_eq!(step.kind, ServerToolKind::Search);
                assert_eq!(step.queries, vec!["one", "two"]);
                assert_eq!(
                    step.results.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(),
                    vec!["https://a.example", "https://b.example"]
                );
                assert_eq!(step.status, ToolStatus::Done);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        match &view.steps[1] {
            Step::Search(step) => {
                assert_eq!(step.key, "t3");
                assert_eq!(step.kind, ServerToolKind::DeepSearch);
                assert_eq!(step.queries, vec!["deep one", "deep two"]);
                assert_eq!(
                    step.results.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(),
                    vec!["https://c.example", "https://d.example"]
                );
                assert_eq!(step.status, ToolStatus::Done);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        assert_eq!(
            view.search_results.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(),
            vec![
                "https://a.example",
                "https://b.example",
                "https://c.example",
                "https://d.example"
            ]
        );
        assert_eq!(view.sources.len(), 4);
    }

    #[test]
    fn marks_tool_status_from_results_and_streaming_state() {
        let failed = build_reply_view(
            &assistant(vec![
                search_use("t1", ServerToolKind::Search, "q"),
                search_result(
                    "t1",
                    ServerToolKind::Search,
                    vec![WebSearchItem::Error {
                        error_code: "rate_limit".into(),
                    }],
                ),
            ]),
            false,
        );
        assert!(matches!(
            &failed.steps[0],
            Step::Search(step) if step.status == ToolStatus::Failed
        ));

        let pending_blocks = vec![search_use("t1", ServerToolKind::Search, "q")];
        let streaming = build_reply_view(&assistant(pending_blocks.clone()), true);
        let finished = build_reply_view(&assistant(pending_blocks), false);
        assert!(matches!(
            &streaming.steps[0],
            Step::Search(step) if step.status == ToolStatus::Wip
        ));
        assert!(matches!(
            &finished.steps[0],
            Step::Search(step) if step.status == ToolStatus::Failed
        ));

        let open = tool_use(
            "open1",
            ServerToolInput::OpenPage {
                url: "https://example.com".into(),
            },
        );
        let failed_fetch = build_reply_view(
            &assistant(vec![
                open.clone(),
                fetch_result(
                    "open1",
                    ServerToolKind::ReadLink,
                    WebFetchContent::Error {
                        error_code: "not_found".into(),
                    },
                ),
            ]),
            false,
        );
        assert!(matches!(
            &failed_fetch.steps[0],
            Step::Open(step) if step.pages[0].status == ToolStatus::Failed
        ));
        let done_fetch = build_reply_view(
            &assistant(vec![
                open,
                fetch_result(
                    "open1",
                    ServerToolKind::ReadLink,
                    WebFetchContent::Result {
                        url: "https://fetched.example".into(),
                        title: Some("Fetched".into()),
                        published_at: None,
                        data: String::new(),
                    },
                ),
            ]),
            false,
        );
        assert!(matches!(
            &done_fetch.steps[0],
            Step::Open(step) if step.pages[0].status == ToolStatus::Done
        ));
    }

    #[test]
    fn builds_open_find_and_read_link_steps() {
        let view = build_reply_view(
            &assistant(vec![
                tool_use(
                    "open1",
                    ServerToolInput::OpenPage {
                        url: String::new(),
                    },
                ),
                fetch_result(
                    "open1",
                    ServerToolKind::ReadLink,
                    WebFetchContent::Result {
                        url: "https://fetched.example".into(),
                        title: Some("Fetched".into()),
                        published_at: None,
                        data: String::new(),
                    },
                ),
                tool_use(
                    "find1",
                    ServerToolInput::FindInPage {
                        url: "https://example.com".into(),
                        pattern: "needle".into(),
                    },
                ),
                tool_use(
                    "read1",
                    ServerToolInput::ReadLink {
                        url: "https://read.example".into(),
                    },
                ),
                tool_use(
                    "read2",
                    ServerToolInput::ReadLink {
                        url: "https://done.example".into(),
                    },
                ),
                fetch_result(
                    "read2",
                    ServerToolKind::ReadLink,
                    WebFetchContent::Result {
                        url: "https://done.example".into(),
                        title: Some("Done".into()),
                        published_at: None,
                        data: String::new(),
                    },
                ),
                tool_use(
                    "read3",
                    ServerToolInput::ReadLink {
                        url: String::new(),
                    },
                ),
            ]),
            true,
        );
        assert_eq!(view.steps.len(), 3);
        match &view.steps[0] {
            Step::Open(step) => {
                assert_eq!(step.pages.len(), 1);
                assert_eq!(step.pages[0].id, "open1");
                assert_eq!(step.pages[0].url.as_deref(), Some("https://fetched.example"));
                assert_eq!(step.pages[0].title, "Fetched");
                assert_eq!(step.pages[0].status, ToolStatus::Done);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        match &view.steps[1] {
            Step::Find(step) => {
                assert_eq!(step.patterns.len(), 1);
                assert_eq!(step.patterns[0].pattern, "needle");
                assert_eq!(step.patterns[0].status, ToolStatus::Wip);
            }
            other => panic!("unexpected step: {other:?}"),
        }
        match &view.steps[2] {
            Step::ReadLink(step) => {
                assert_eq!(step.links.len(), 1);
                assert_eq!(step.links[0].id, "read1");
                assert_eq!(step.links[0].url.as_deref(), Some("https://read.example"));
                assert_eq!(step.links[0].status, ToolStatus::Wip);
            }
            other => panic!("unexpected step: {other:?}"),
        }
    }

    #[test]
    fn deep_search_fetch_registers_a_source() {
        let view = build_reply_view(
            &assistant(vec![
                ReplyBlock::ServerToolUse(ServerToolUseBlock {
                    id: "open1".into(),
                    name: "deepseek_read_url".into(),
                    input: ServerToolInput::OpenPage {
                        url: String::new(),
                    },
                    kind: ServerToolKind::DeepSearch,
                }),
                fetch_result(
                    "open1",
                    ServerToolKind::DeepSearch,
                    WebFetchContent::Result {
                        url: "https://deep.example".into(),
                        title: Some("Deep".into()),
                        published_at: Some("2024-01-01".into()),
                        data: "text".into(),
                    },
                ),
            ]),
            false,
        );
        assert_eq!(view.sources.len(), 1);
        assert_eq!(view.sources[0].url, "https://deep.example");
        assert_eq!(view.sources[0].title, "Deep");
        assert_eq!(view.sources[0].published_at.as_deref(), Some("2024-01-01"));
        assert!(matches!(
            &view.steps[0],
            Step::Open(step) if step.pages[0].url.as_deref() == Some("https://deep.example")
        ));
    }

    #[test]
    fn computes_total_thinking_seconds() {
        let make_view = |blocks: Vec<ReplyBlock>| ReplyView {
            steps: vec![Step::Thinking(ThinkingStep {
                key: "thinking-0".into(),
                blocks,
            })],
            ..Default::default()
        };
        assert_eq!(get_total_thinking_seconds(&[], 10_000), Some(1));
        let view = make_view(vec![
            thinking_block("a", Some(1.4)),
            ReplyBlock::Thinking {
                thinking: "b".into(),
                signature: None,
                started_at: Some(1_000),
                ended_at: Some(2_200),
                elapsed_seconds: None,
            },
        ]);
        assert_eq!(get_total_thinking_seconds(&view.steps, 10_000), Some(3));
        let open = make_view(vec![ReplyBlock::Thinking {
            thinking: "c".into(),
            signature: None,
            started_at: Some(1_000),
            ended_at: None,
            elapsed_seconds: None,
        }]);
        assert_eq!(get_total_thinking_seconds(&open.steps, 4_600), Some(4));
        let missing = make_view(vec![thinking_block("d", None)]);
        assert_eq!(get_total_thinking_seconds(&missing.steps, 10_000), None);
    }

    #[test]
    fn formats_area_titles_for_response_and_streaming_states() {
        let locale = Locale::EN_US;
        let duration = |seconds: f64| ReplyView {
            steps: vec![Step::Thinking(ThinkingStep {
                key: "thinking-0".into(),
                blocks: vec![thinking_block("thought", Some(seconds))],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &duration(1.0), false, 0, true),
            crate::translate_args(locale, "message.think.duration", &[("count", "1")])
        );
        assert_eq!(
            get_area_title(locale, &duration(2.0), false, 0, true),
            crate::translate_args(locale, "message.think.duration.plural", &[("count", "2")])
        );
        let missing_start = ReplyView {
            steps: vec![Step::Thinking(ThinkingStep {
                key: "thinking-0".into(),
                blocks: vec![thinking_block("thought", None)],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &missing_start, false, 0, true),
            translate(locale, "thinking.switch")
        );
        assert_eq!(
            get_area_title(locale, &ReplyView::default(), false, 0, false),
            translate(locale, "message.think.stopped")
        );
        assert_eq!(
            get_area_title(locale, &ReplyView::default(), true, 0, false),
            translate(locale, "message.thinking")
        );

        let search = |kind: ServerToolKind| ReplyView {
            steps: vec![Step::Search(SearchStep {
                key: "t1".into(),
                kind,
                queries: Vec::new(),
                results: Vec::new(),
                status: ToolStatus::Wip,
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &search(ServerToolKind::ImageSearch), true, 0, false),
            translate(locale, "image.searching")
        );
        assert_eq!(
            get_area_title(locale, &search(ServerToolKind::DeepImageSearch), true, 0, false),
            translate(locale, "image.searching")
        );
        assert_eq!(
            get_area_title(locale, &search(ServerToolKind::DeepSearch), true, 0, false),
            translate(locale, "deep.search.searching")
        );

        let open = ReplyView {
            steps: vec![Step::Open(OpenStep {
                pages: vec![PageItem {
                    id: "p".into(),
                    url: None,
                    title: "Page".into(),
                    status: ToolStatus::Wip,
                }],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &open, true, 0, false),
            translate(locale, "group.title.tool.open")
        );
        let find = ReplyView {
            steps: vec![Step::Find(FindStep {
                patterns: vec![FindItem {
                    id: "f".into(),
                    pattern: "needle".into(),
                    status: ToolStatus::Wip,
                }],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &find, true, 0, false),
            translate(locale, "group.title.tool.open")
        );
        let read = ReplyView {
            steps: vec![Step::ReadLink(ReadLinkStep {
                links: vec![PageItem {
                    id: "r".into(),
                    url: Some("https://example.com".into()),
                    title: "Page".into(),
                    status: ToolStatus::Wip,
                }],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &read, true, 0, false),
            translate(locale, "reading.link")
        );
        let done = ReplyView {
            steps: vec![Step::ReadLink(ReadLinkStep {
                links: vec![PageItem {
                    id: "r".into(),
                    url: Some("https://example.com".into()),
                    title: "Page".into(),
                    status: ToolStatus::Done,
                }],
            })],
            ..Default::default()
        };
        assert_eq!(
            get_area_title(locale, &done, true, 0, false),
            translate(locale, "message.thinking")
        );
    }
}
