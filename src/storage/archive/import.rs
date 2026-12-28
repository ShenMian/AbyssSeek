use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

use regex::Regex;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

use super::zip_io::{open_zip, read_entry_bytes, read_entry_json};
use super::{
    BackupError, EXPORT_FORMAT_VERSION, INDEX_PATH, MANIFEST_PATH, ParsedArchive, USER_PATH,
    file_owner, parse_session_path, session_files_dir,
};
use crate::domain::latest_reminder::parse_timestamp;
use crate::domain::types::{
    AssistantMessage, FileAttachment, Message, ReplyBlock, ReplyStatus, ServerToolInput,
    ServerToolKind, ServerToolUseBlock, Session, StopReason, UserMessage, WebFetchContent,
    WebFetchToolResultBlock, WebSearchItem, WebSearchToolResultBlock,
};
use crate::storage::db::ImageFile;

// ---------------------------------------------------------------------------
// Import validation (archive JSON -> local domain types)
// ---------------------------------------------------------------------------

fn invalid() -> BackupError {
    BackupError::Incomplete
}

fn record(value: &Value) -> Result<&Map<String, Value>, BackupError> {
    value.as_object().ok_or_else(invalid)
}

fn field<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a Value, BackupError> {
    map.get(key).ok_or_else(invalid)
}

fn read_string(value: &Value) -> Result<String, BackupError> {
    value.as_str().map(str::to_owned).ok_or_else(invalid)
}

fn read_bool(value: &Value) -> Result<bool, BackupError> {
    value.as_bool().ok_or_else(invalid)
}

fn read_number(value: &Value) -> Result<f64, BackupError> {
    value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(invalid)
}

fn read_count(value: &Value) -> Result<u64, BackupError> {
    value
        .as_u64()
        .filter(|n| *n <= 9_007_199_254_740_991)
        .ok_or_else(invalid)
}

fn read_nullable<T>(
    value: &Value,
    read: impl FnOnce(&Value) -> Result<T, BackupError>,
) -> Result<Option<T>, BackupError> {
    if value.is_null() {
        Ok(None)
    } else {
        read(value).map(Some)
    }
}

fn read_time(value: &Value) -> Result<String, BackupError> {
    static TIME_RE: OnceLock<Regex> = OnceLock::new();
    let regex = TIME_RE.get_or_init(|| {
        Regex::new(r"^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d+))?Z$").expect("valid regex")
    });
    let raw = value.as_str().ok_or_else(invalid)?;
    let Some(captures) = regex.captures(raw) else {
        return Err(invalid());
    };
    let base = &captures[1];
    let fraction = captures.get(2).map(|m| m.as_str()).unwrap_or("");
    let millis: String = format!("{fraction:0<3}").chars().take(3).collect();
    let normalized = format!("{base}.{millis}Z");
    normalized.parse::<jiff::Timestamp>().map_err(|_| invalid())?;
    Ok(raw.to_owned())
}

fn read_session_id(value: &Value) -> Result<String, BackupError> {
    let id = read_string(value)?;
    if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
        return Err(invalid());
    }
    Ok(id)
}

fn read_enum<'a>(value: &Value, allowed: &[&'a str]) -> Result<&'a str, BackupError> {
    let raw = value.as_str().ok_or_else(invalid)?;
    allowed
        .iter()
        .copied()
        .find(|candidate| *candidate == raw)
        .ok_or_else(invalid)
}

#[derive(Clone, Debug)]
struct SearchResult {
    url: String,
    title: String,
    snippet: String,
    published_at: Option<String>,
    site_name: Option<String>,
    site_icon: Option<String>,
}

#[derive(Clone, Debug)]
struct FileEntry {
    id: String,
    file_name: String,
    file_size: u64,
    export_path: Option<String>,
    is_image: bool,
}

#[derive(Clone, Debug)]
enum Fragment {
    Request(String),
    Response(String),
    TemplateResponse(String),
    Think {
        content: String,
        elapsed_secs: Option<f64>,
    },
    Ignored,
    ToolSearch {
        queries: Vec<String>,
        results: Vec<SearchResult>,
        status: Option<String>,
    },
    ToolOpen {
        status: String,
        url: Option<String>,
        title: Option<String>,
        published_at: Option<String>,
    },
    ToolFind {
        status: String,
        pattern: Option<String>,
    },
    ReadLink {
        results: Vec<ReadLinkResult>,
    },
    File(Vec<FileEntry>),
}

#[derive(Clone, Debug)]
struct ReadLinkResult {
    signature: String,
    url: Option<String>,
    title: Option<String>,
}

fn read_search_result(value: &Value) -> Result<SearchResult, BackupError> {
    let item = record(value)?;
    Ok(SearchResult {
        url: read_string(field(item, "url")?)?,
        title: read_string(field(item, "title")?)?,
        snippet: read_string(field(item, "snippet")?)?,
        published_at: read_nullable(field(item, "published_at")?, read_time)?,
        site_name: read_nullable(field(item, "site_name")?, read_string)?,
        site_icon: match item.get("site_icon") {
            None => None,
            Some(v) => read_nullable(v, read_string)?,
        },
    })
}

fn read_file_entry(value: &Value) -> Result<FileEntry, BackupError> {
    let item = record(value)?;
    let _ = read_time(field(item, "inserted_at")?)?;
    Ok(FileEntry {
        id: read_string(field(item, "id")?)?,
        file_name: read_string(field(item, "file_name")?)?,
        file_size: read_count(field(item, "file_size")?)?,
        export_path: read_nullable(field(item, "export_path")?, read_string)?,
        is_image: read_bool(field(item, "is_image")?)?,
    })
}

fn read_tool_metadata(item: &Map<String, Value>) -> Result<(), BackupError> {
    if let Some(value) = item.get("stage_id") {
        read_count(value)?;
    }
    if let Some(value) = item.get("group_id") {
        read_count(value)?;
    }
    Ok(())
}

fn read_fragment(value: &Value) -> Result<Fragment, BackupError> {
    let item = record(value)?;
    let kind = read_string(field(item, "type")?)?;
    match kind.as_str() {
        "REQUEST" => Ok(Fragment::Request(read_string(field(item, "content")?)?)),
        "RESPONSE" => Ok(Fragment::Response(read_string(field(item, "content")?)?)),
        "TEMPLATE_RESPONSE" => Ok(Fragment::TemplateResponse(read_string(field(item, "content")?)?)),
        "THINK" => Ok(Fragment::Think {
            content: read_string(field(item, "content")?)?,
            elapsed_secs: read_nullable(field(item, "elapsed_secs")?, read_number)?,
        }),
        "TIP" | "CONTENT_RISK" => {
            let _ = read_string(field(item, "content")?)?;
            let _ = read_enum(field(item, "style")?, &["INFO", "WARNING", "CAUTION"])?;
            Ok(Fragment::Ignored)
        }
        "PARTIAL_FILE_READ" => {
            let ratio = read_number(field(item, "ratio")?)?;
            if !(0.0..=100.0).contains(&ratio) {
                return Err(invalid());
            }
            Ok(Fragment::Ignored)
        }
        "TOOL_SEARCH" => {
            let queries = field(item, "queries")?
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(read_string)
                .collect::<Result<Vec<_>, _>>()?;
            let results = field(item, "results")?
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(read_search_result)
                .collect::<Result<Vec<_>, _>>()?;
            let status = match item.get("status") {
                None => None,
                Some(value) => Some(read_enum(value, &["WIP", "FINISHED", "FAILED"])?.to_owned()),
            };
            read_tool_metadata(item)?;
            Ok(Fragment::ToolSearch {
                queries,
                results,
                status,
            })
        }
        "TOOL_OPEN" => {
            let status = read_enum(field(item, "status")?, &["WIP", "FINISHED", "FAILED"])?.to_owned();
            let url = read_nullable(field(item, "url")?, read_string)?;
            let title = read_nullable(field(item, "title")?, read_string)?;
            if let Some(value) = item.get("snippet") {
                read_nullable(value, read_string)?;
            }
            if let Some(value) = item.get("site_name") {
                read_nullable(value, read_string)?;
            }
            let published_at = read_nullable(field(item, "published_at")?, read_time)?;
            read_tool_metadata(item)?;
            Ok(Fragment::ToolOpen {
                status,
                url,
                title,
                published_at,
            })
        }
        "TOOL_FIND" => {
            let status = read_enum(
                field(item, "status")?,
                &["WIP", "FINISHED", "NO_RESULT", "FAILED"],
            )?
            .to_owned();
            let pattern = match item.get("pattern") {
                None => None,
                Some(value) => Some(read_string(value)?),
            };
            read_tool_metadata(item)?;
            Ok(Fragment::ToolFind { status, pattern })
        }
        "READ_LINK" => {
            let results = field(item, "results")?
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(|value| {
                    let entry = record(value)?;
                    Ok(ReadLinkResult {
                        signature: read_string(field(entry, "signature")?)?,
                        url: match entry.get("url") {
                            None => None,
                            Some(value) => Some(read_string(value)?),
                        },
                        title: match entry.get("title") {
                            None => None,
                            Some(value) => read_nullable(value, read_string)?,
                        },
                    })
                })
                .collect::<Result<Vec<_>, BackupError>>()?;
            Ok(Fragment::ReadLink { results })
        }
        "FILE" => {
            let files = field(item, "files")?
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(read_file_entry)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Fragment::File(files))
        }
        "TOOL_IMAGE_SEARCH" => {
            let _ = read_enum(field(item, "status")?, &["WIP", "FINISHED", "FAILED"])?;
            if let Some(indexes) = item.get("image_indexes") {
                for value in indexes.as_array().ok_or_else(invalid)? {
                    read_count(value)?;
                }
            }
            read_tool_metadata(item)?;
            for value in field(item, "results")?.as_array().ok_or_else(invalid)? {
                let entry = record(value)?;
                let _ = read_string(field(entry, "title")?)?;
                let _ = read_string(field(entry, "source_page_url")?)?;
                let _ = read_string(field(entry, "snippet")?)?;
                let _ = read_nullable(field(entry, "site_name")?, read_string)?;
                let _ = read_nullable(field(entry, "published_at")?, read_time)?;
            }
            Ok(Fragment::Ignored)
        }
        _ => Err(invalid()),
    }
}

#[derive(Clone, Debug)]
struct ArchivedMessage {
    id: u64,
    parent_id: Option<u64>,
    role: &'static str,
    status: String,
    thinking_enabled: bool,
    search_enabled: bool,
    inserted_at: String,
    fragments: Vec<Fragment>,
}

fn read_message(value: &Value) -> Result<ArchivedMessage, BackupError> {
    let item = record(value)?;
    let role = match read_enum(field(item, "role")?, &["USER", "ASSISTANT"])? {
        "USER" => "USER",
        _ => "ASSISTANT",
    };
    let status = read_enum(
        field(item, "status")?,
        &[
            "WIP",
            "FINISHED",
            "CONTENT_FILTER",
            "FAILED",
            "INCOMPLETE",
            "CONTEXT_LENGTH_EXCEEDED",
            "TIMEOUT",
        ],
    )?
    .to_owned();
    let thinking_enabled = read_bool(field(item, "thinking_enabled")?)?;
    let search_enabled = read_bool(field(item, "search_enabled")?)?;
    let _ = read_count(field(item, "accumulated_token_usage")?)?;
    let inserted_at = read_time(field(item, "inserted_at")?)?;
    let fragments = field(item, "fragments")?
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .filter_map(|value| read_fragment(value).ok())
        .collect();
    Ok(ArchivedMessage {
        id: read_count(field(item, "id")?)?,
        parent_id: read_nullable(field(item, "parent_id")?, read_count)?,
        role,
        status,
        thinking_enabled,
        search_enabled,
        inserted_at,
        fragments,
    })
}

struct ArchivedSession {
    id: String,
    title: Option<String>,
    pinned: bool,
    current_message_id: u64,
    inserted_at: String,
    updated_at: String,
    messages: Vec<ArchivedMessage>,
}

fn read_session_file(value: &Value) -> Result<ArchivedSession, BackupError> {
    let item = record(value)?;
    Ok(ArchivedSession {
        id: read_session_id(field(item, "id")?)?,
        title: read_nullable(field(item, "title")?, read_string)?,
        pinned: item.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        current_message_id: read_count(field(item, "current_message_id")?)?,
        inserted_at: read_time(field(item, "inserted_at")?)?,
        updated_at: read_time(field(item, "updated_at")?)?,
        messages: field(item, "messages")?
            .as_array()
            .ok_or_else(invalid)?
            .iter()
            .map(read_message)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

struct IndexEntry {
    id: String,
}

fn read_session_index(value: &Value) -> Result<Vec<IndexEntry>, BackupError> {
    let list = value.as_array().ok_or_else(invalid)?;
    list.iter()
        .map(|entry| {
            let item = record(entry)?;
            let _ = read_time(field(item, "inserted_at")?)?;
            let _ = read_time(field(item, "updated_at")?)?;
            let _ = read_nullable(field(item, "title")?, read_string)?;
            let _ = read_count(field(item, "message_count")?)?;
            Ok(IndexEntry {
                id: read_session_id(field(item, "id")?)?,
            })
        })
        .collect()
}

fn to_file(file: &FileEntry) -> FileAttachment {
    FileAttachment {
        id: file.id.clone(),
        server_id: None,
        image_size_checked: false,
        name: file.file_name.clone(),
        size: file.file_size,
        is_image: file.is_image,
        mime_type: String::new(),
    }
}

fn to_user(message: &ArchivedMessage) -> UserMessage {
    let mut content = String::new();
    let mut files = Vec::new();
    for fragment in &message.fragments {
        match fragment {
            Fragment::Request(text) => content.push_str(text),
            Fragment::File(entries) => files.extend(entries.iter().map(to_file)),
            _ => {}
        }
    }
    UserMessage {
        id: message.id.to_string(),
        created_at: parse_timestamp(&message.inserted_at).unwrap_or(0),
        content,
        files,
        parent_id: None,
        selected_child_id: None,
    }
}

fn tool_blocks(id: String, input: ServerToolInput, kind: ServerToolKind, result: Option<ReplyBlock>) -> Vec<ReplyBlock> {
    let mut blocks = vec![ReplyBlock::ServerToolUse(ServerToolUseBlock {
        id: id.clone(),
        name: if kind == ServerToolKind::ReadLink {
            "deepseek_read_url".to_owned()
        } else {
            "deepseek_web_search".to_owned()
        },
        input,
        kind,
    })];
    if let Some(result) = result {
        blocks.push(result);
    }
    blocks
}

fn fetched_content(url: &str, title: Option<&str>, published_at: Option<&str>) -> WebFetchContent {
    WebFetchContent::Result {
        url: url.to_owned(),
        title: title.map(str::to_owned),
        published_at: published_at.map(str::to_owned),
        data: String::new(),
    }
}

fn to_blocks(fragments: &[Fragment], message_id: &str) -> Vec<ReplyBlock> {
    let deep_search = fragments
        .iter()
        .any(|fragment| matches!(fragment, Fragment::ToolOpen { .. } | Fragment::ToolFind { .. }));
    let search_kind = if deep_search {
        ServerToolKind::DeepSearch
    } else {
        ServerToolKind::Search
    };
    let mut blocks = Vec::new();
    for (index, fragment) in fragments.iter().enumerate() {
        let id = format!("history-{message_id}-{index}");
        match fragment {
            Fragment::Response(content) => blocks.push(ReplyBlock::Text {
                text: content.clone(),
                citations: Vec::new(),
                is_template: false,
            }),
            Fragment::TemplateResponse(content) => blocks.push(ReplyBlock::Text {
                text: content.clone(),
                citations: Vec::new(),
                is_template: true,
            }),
            Fragment::Think {
                content,
                elapsed_secs,
            } => blocks.push(ReplyBlock::Thinking {
                thinking: content.clone(),
                signature: None,
                started_at: None,
                ended_at: None,
                elapsed_seconds: *elapsed_secs,
            }),
            Fragment::ToolSearch {
                queries,
                results,
                status,
            } => {
                let result = match status.as_deref() {
                    Some("WIP") | None => None,
                    Some("FAILED") => Some(WebSearchToolResultBlock {
                        tool_use_id: id.clone(),
                        kind: search_kind,
                        content: vec![WebSearchItem::Error {
                            error_code: "unavailable".into(),
                        }],
                    }),
                    _ => Some(WebSearchToolResultBlock {
                        tool_use_id: id.clone(),
                        kind: search_kind,
                        content: results
                            .iter()
                            .filter(|result| crate::domain::view::is_web_url(&result.url))
                            .map(|result| WebSearchItem::Result {
                                url: result.url.clone(),
                                title: result.title.clone(),
                                image_url: None,
                                snippet: Some(result.snippet.clone()),
                                site_icon: result
                                    .site_icon
                                    .clone()
                                    .filter(|icon| crate::domain::view::is_web_url(icon)),
                                site_name: result.site_name.clone(),
                                encrypted_content: String::new(),
                                page_age: result.published_at.clone(),
                            })
                            .collect(),
                    }),
                };
                blocks.extend(tool_blocks(
                    id,
                    ServerToolInput::Search {
                        query: queries.first().cloned(),
                        queries: queries.clone(),
                    },
                    search_kind,
                    result.map(ReplyBlock::WebSearchToolResult),
                ));
            }
            Fragment::ToolOpen {
                status,
                url,
                title,
                published_at,
            } => {
                let Some(url) = url.as_deref().filter(|url| crate::domain::view::is_web_url(url)) else {
                    continue;
                };
                let result = match status.as_str() {
                    "WIP" => None,
                    "FINISHED" => Some(WebFetchToolResultBlock {
                        tool_use_id: id.clone(),
                        kind: ServerToolKind::DeepSearch,
                        content: fetched_content(url, title.as_deref(), published_at.as_deref()),
                        signature: None,
                    }),
                    _ => Some(WebFetchToolResultBlock {
                        tool_use_id: id.clone(),
                        kind: ServerToolKind::DeepSearch,
                        content: WebFetchContent::Error {
                            error_code: "unavailable".into(),
                        },
                        signature: None,
                    }),
                };
                blocks.extend(tool_blocks(
                    id,
                    ServerToolInput::OpenPage { url: url.to_owned() },
                    ServerToolKind::DeepSearch,
                    result.map(ReplyBlock::WebFetchToolResult),
                ));
            }
            Fragment::ToolFind { status, pattern } => {
                let content = match status.as_str() {
                    "WIP" => None,
                    "FINISHED" => Some(fetched_content("", None, None)),
                    _ => Some(WebFetchContent::Error {
                        error_code: "unavailable".into(),
                    }),
                };
                let result = content.map(|content| WebFetchToolResultBlock {
                    tool_use_id: id.clone(),
                    kind: ServerToolKind::DeepSearch,
                    content,
                    signature: None,
                });
                blocks.extend(tool_blocks(
                    id,
                    ServerToolInput::FindInPage {
                        url: String::new(),
                        pattern: pattern.clone().unwrap_or_default(),
                    },
                    ServerToolKind::DeepSearch,
                    result.map(ReplyBlock::WebFetchToolResult),
                ));
            }
            Fragment::ReadLink { results } => {
                for (result_index, result) in results.iter().enumerate() {
                    let url = result
                        .url
                        .clone()
                        .filter(|url| crate::domain::view::is_web_url(url))
                        .unwrap_or_default();
                    if url.is_empty() && result.signature.trim().is_empty() {
                        continue;
                    }
                    let tool_id = format!("{id}-{result_index}");
                    let fetch = WebFetchToolResultBlock {
                        tool_use_id: tool_id.clone(),
                        kind: ServerToolKind::ReadLink,
                        content: fetched_content(&url, result.title.as_deref(), None),
                        signature: Some(result.signature.clone()),
                    };
                    blocks.extend(tool_blocks(
                        tool_id,
                        ServerToolInput::ReadLink { url },
                        ServerToolKind::ReadLink,
                        Some(ReplyBlock::WebFetchToolResult(fetch)),
                    ));
                }
            }
            Fragment::Request(_) | Fragment::File(_) | Fragment::Ignored => {}
        }
    }
    blocks
}

fn to_assistant(message: &ArchivedMessage) -> AssistantMessage {
    let id = message.id.to_string();
    let blocks = to_blocks(&message.fragments, &id);
    let refused = message.status == "CONTENT_FILTER";
    let status = match message.status.as_str() {
        "FINISHED" | "CONTENT_FILTER" => ReplyStatus::Done,
        "FAILED" | "CONTEXT_LENGTH_EXCEEDED" | "TIMEOUT" => ReplyStatus::Error,
        "INCOMPLETE" | "WIP" => ReplyStatus::Stopped,
        _ => ReplyStatus::Stopped,
    };
    let mut reply = AssistantMessage {
        id,
        created_at: parse_timestamp(&message.inserted_at).unwrap_or(0),
        model: None,
        thinking: Some(message.thinking_enabled),
        search: Some(message.search_enabled),
        latest_reminder: None,
        prefix: false,
        status,
        blocks,
        stop_reason: refused.then_some(StopReason::Refusal),
        stop_details: None,
        usage: None,
        error: None,
        parent_id: None,
        selected_child_id: None,
    };
    if refused {
        reply.blocks.retain(|block| match block {
            ReplyBlock::Thinking { .. } => false,
            ReplyBlock::Text { is_template, .. } => *is_template,
            _ => true,
        });
    }
    reply
}

struct LocalSession {
    session: Session,
    images: HashMap<String, String>,
}

fn build_tree(file: &ArchivedSession) -> Result<LocalSession, BackupError> {
    let mut sorted = file.messages.clone();
    sorted.sort_by_key(|message| message.id);
    let mut by_id: HashMap<u64, usize> = HashMap::new();
    let mut messages: Vec<Message> = Vec::new();
    for message in &sorted {
        let parent_index = match message.parent_id {
            None => {
                if message.role != "USER" {
                    return Err(BackupError::InvalidBranches);
                }
                None
            }
            Some(parent_id) => {
                let Some(&index) = by_id.get(&parent_id) else {
                    return Err(BackupError::InvalidBranches);
                };
                let parent_role = messages[index].role();
                let role = if message.role == "USER" {
                    crate::domain::types::Role::User
                } else {
                    crate::domain::types::Role::Assistant
                };
                if parent_role == role {
                    return Err(BackupError::InvalidBranches);
                }
                Some(index)
            }
        };
        if by_id.contains_key(&message.id) {
            return Err(BackupError::InvalidBranches);
        }
        let mut local = if message.role == "USER" {
            Message::User(to_user(message))
        } else {
            Message::Assistant(to_assistant(message))
        };
        if let Some(parent_index) = parent_index {
            let parent_id = messages[parent_index].id().to_owned();
            local.set_parent_id(Some(parent_id));
            messages[parent_index].set_selected_child_id(Some(local.id().to_owned()));
        }
        by_id.insert(message.id, messages.len());
        messages.push(local);
    }
    if messages.is_empty() {
        return Ok(LocalSession {
            session: Session {
                id: file.id.clone(),
                title: file.title.clone().unwrap_or_default(),
                created_at: parse_timestamp(&file.inserted_at).unwrap_or(0),
                updated_at: parse_timestamp(&file.updated_at).unwrap_or(0),
                messages,
                root_message_id: None,
                pinned: file.pinned,
            },
            images: HashMap::new(),
        });
    }
    let Some(&current_index) = by_id.get(&file.current_message_id) else {
        return Err(BackupError::InvalidBranches);
    };
    messages[current_index].set_selected_child_id(None);
    let mut current_index = current_index;
    let mut root_id = messages[current_index].id().to_owned();
    while let Some(parent_id) = messages[current_index].parent_id().map(str::to_owned) {
        let parent_num: u64 = parent_id.parse().map_err(|_| BackupError::InvalidBranches)?;
        let Some(&parent_index) = by_id.get(&parent_num) else {
            return Err(BackupError::InvalidBranches);
        };
        let child_id = messages[current_index].id().to_owned();
        messages[parent_index].set_selected_child_id(Some(child_id));
        current_index = parent_index;
        root_id = messages[current_index].id().to_owned();
    }
    let mut images = HashMap::new();
    for message in &file.messages {
        for fragment in &message.fragments {
            let Fragment::File(entries) = fragment else {
                continue;
            };
            for entry in entries {
                if !entry.is_image {
                    continue;
                }
                let Some(path) = entry.export_path.as_deref() else {
                    continue;
                };
                let path: String = path.nfc().collect();
                if !path.starts_with(&session_files_dir(&file.id)) {
                    return Err(BackupError::InvalidFiles);
                }
                if let Some(existing) = images.get(&path)
                    && existing != &entry.id {
                        return Err(BackupError::InvalidFiles);
                    }
                images.insert(path, entry.id.clone());
            }
        }
    }
    Ok(LocalSession {
        session: Session {
            id: file.id.clone(),
            title: file.title.clone().unwrap_or_default(),
            created_at: parse_timestamp(&file.inserted_at).unwrap_or(0),
            updated_at: parse_timestamp(&file.updated_at).unwrap_or(0),
            messages,
            root_message_id: Some(root_id),
            pinned: file.pinned,
        },
        images,
    })
}

/// Checks ZIP structure and the first manifest entry only.
pub(super) fn check_manifest(value: &Value) -> Result<(), BackupError> {
    let item = record(value)?;
    let version = item.get("export_format_version");
    if let Some(number) = version.and_then(Value::as_f64) {
        if number > EXPORT_FORMAT_VERSION as f64 {
            return Err(BackupError::NewerVersion);
        }
        if number != EXPORT_FORMAT_VERSION as f64 {
            return Err(BackupError::InvalidVersion);
        }
        return Ok(());
    }
    Err(BackupError::InvalidVersion)
}

pub fn check_archive_format(bytes: &[u8]) -> Result<(), BackupError> {
    let mut contents = open_zip(bytes)?;
    let Some(first) = contents.entries.first().cloned() else {
        return Err(BackupError::Unrecognized);
    };
    if first.path != MANIFEST_PATH {
        return Err(BackupError::Unrecognized);
    }
    let manifest = read_entry_json(&mut contents, &first)?;
    check_manifest(&manifest)
}

pub(super) fn detect_image_type(bytes: &[u8]) -> String {
    let starts = |prefix: &[u8]| bytes.starts_with(prefix);
    if starts(&[0xff, 0xd8, 0xff]) {
        return "image/jpeg".into();
    }
    if starts(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return "image/png".into();
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return "image/gif".into();
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp".into();
    }
    if starts(b"BM") {
        return "image/bmp".into();
    }
    if starts(&[0x49, 0x49, 0x2a, 0]) || starts(&[0x4d, 0x4d, 0, 0x2a]) {
        return "image/tiff".into();
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis") {
        return "image/avif".into();
    }
    String::new()
}

/// Fully validates and converts a ZIP v3 archive into local sessions and image originals.
pub fn parse_archive(bytes: &[u8]) -> Result<ParsedArchive, BackupError> {
    let mut contents = open_zip(bytes)?;
    let entries = contents.entries.clone();
    let Some(first) = entries.first().cloned() else {
        return Err(BackupError::Unrecognized);
    };
    if first.path != MANIFEST_PATH {
        return Err(BackupError::Unrecognized);
    }
    check_manifest(&read_entry_json(&mut contents, &first)?)?;

    let mut files_by_session: HashMap<String, Vec<usize>> = HashMap::new();
    for (position, entry) in entries.iter().enumerate() {
        if let Some(id) = parse_session_path(&entry.path) {
            files_by_session.entry(id.to_owned()).or_default();
        } else if let Some(owner) = file_owner(&entry.path)
            && let Some(list) = files_by_session.get_mut(owner) {
                list.push(position);
            }
    }
    let mut imported: HashSet<String> = HashSet::new();
    let mut index: Option<Vec<IndexEntry>> = None;
    let mut current_session_id: Option<String> = None;
    let mut sessions: Vec<Session> = Vec::new();
    let mut stored_images: HashMap<String, (Vec<u8>, u64)> = HashMap::new();
    let mut image_mimes: HashMap<String, String> = HashMap::new();
    let mut processed_file_entries: HashSet<usize> = HashSet::new();

    for (position, entry) in entries.iter().enumerate() {
        if position == 0 {
            continue;
        }
        let path = &entry.path;
        if path == USER_PATH && index.is_none() && imported.is_empty() {
            continue;
        }
        if let Some(session_id) = parse_session_path(path).map(str::to_owned) {
            if index.is_some() {
                return Err(BackupError::Incomplete);
            }
            let json = read_entry_json(&mut contents, entry)?;
            let archived = read_session_file(&json)?;
            let local = build_tree(&archived)?;
            if local.session.id != session_id || !imported.insert(session_id.clone()) {
                return Err(BackupError::Incomplete);
            }
            for &file_position in files_by_session.get(&session_id).into_iter().flatten() {
                let file_entry = &entries[file_position];
                let Some(file_id) = local.images.get(&file_entry.path) else {
                    continue;
                };
                processed_file_entries.insert(file_position);
                let existing_offset = stored_images.get(file_id).map(|(_, offset)| *offset);
                if existing_offset.is_some_and(|offset| file_entry.offset >= offset) {
                    continue;
                }
                let image_bytes = read_entry_bytes(&mut contents, file_entry)?;
                let mime = detect_image_type(&image_bytes);
                stored_images.insert(file_id.clone(), (image_bytes, file_entry.offset));
                if !mime.is_empty() {
                    image_mimes.insert(file_id.clone(), mime);
                }
            }
            current_session_id = Some(session_id);
            sessions.push(local.session);
            continue;
        }
        if path == INDEX_PATH && index.is_none() {
            index = Some(read_session_index(&read_entry_json(&mut contents, entry)?)?);
            continue;
        }
        if index.is_some() {
            let owner = file_owner(path);
            if !owner.is_some_and(|owner| imported.contains(owner)) {
                return Err(BackupError::Incomplete);
            }
            if processed_file_entries.contains(&position) {
                continue;
            }
            // Images not referenced by their session are validated structurally and skipped.
            continue;
        }
        match current_session_id.as_deref() {
            Some(current)
                if path.starts_with(&session_files_dir(current))
                    && !processed_file_entries.contains(&position) =>
            {
                // A file entry placed after its session but not referenced by it; validate and skip.
            }
            _ => return Err(BackupError::Incomplete),
        }
    }

    let Some(index) = index else {
        return Err(BackupError::Incomplete);
    };
    let listed: HashSet<&str> = index.iter().map(|entry| entry.id.as_str()).collect();
    if listed.len() != index.len()
        || listed.len() != imported.len()
        || imported.iter().any(|id| !listed.contains(id.as_str()))
    {
        return Err(BackupError::Incomplete);
    }
    // Bring concrete MIME types from the image originals to attachments that have them.
    for session in &mut sessions {
        for message in &mut session.messages {
            if let Message::User(user) = message {
                for attachment in &mut user.files {
                    if attachment.is_image && stored_images.contains_key(&attachment.id)
                        && let Some(mime) = image_mimes.get(&attachment.id) {
                            attachment.mime_type = mime.clone();
                        }
                }
            }
        }
    }
    let images = stored_images
        .into_iter()
        .map(|(id, (bytes, _))| ImageFile { id, bytes })
        .collect();
    Ok(ParsedArchive { sessions, images })
}

