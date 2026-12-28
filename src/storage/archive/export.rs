use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
};

use nsh_core::platform::Locale;
use serde_json::{Map, Value, json};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{
    BackupError, EXPORT_FORMAT_VERSION, INDEX_PATH, MANIFEST_PATH, image_path, session_path,
};
use crate::domain::branches::{normalize_session, visible_message_refs};
use crate::domain::describe::describe_reply;
use crate::domain::latest_reminder::{parse_timestamp, timestamp_string};
use crate::domain::types::{
    AssistantMessage, FileAttachment, Message, ReplyBlock, ReplyStatus, ServerToolInput,
    ServerToolKind, ServerToolUseBlock, Session, StopReason, WebFetchContent, WebSearchItem,
};

// ---------------------------------------------------------------------------
// Export conversion (local Session -> archive JSON)
// ---------------------------------------------------------------------------

pub(super) fn strip_citations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[citation:") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + "[citation:".len()..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && tail.as_bytes().get(digits) == Some(&b']') {
            rest = &tail[digits + 1..];
        } else {
            out.push_str("[citation:");
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

fn to_session_file(
    original: &Session,
    locale: Locale,
    export_image: &mut impl FnMut(&FileAttachment) -> Option<String>,
) -> Result<Value, BackupError> {
    let normalized;
    let session = if original.root_message_id.is_some() {
        original
    } else {
        normalized = normalize_session(original.clone());
        &normalized
    };
    let by_id: HashMap<&str, &Message> = session
        .messages
        .iter()
        .map(|m| (m.id(), m))
        .collect();
    let mut numbers: HashMap<&str, u64> = HashMap::new();
    let mut ordered: Vec<&Message> = Vec::new();
    fn visit<'a>(
        message: &'a Message,
        by_id: &HashMap<&str, &'a Message>,
        numbers: &mut HashMap<&'a str, u64>,
        ordered: &mut Vec<&'a Message>,
        depth: usize,
        limit: usize,
    ) -> Result<(), BackupError> {
        if numbers.contains_key(message.id()) {
            return Ok(());
        }
        if let Some(parent_id) = message.parent_id() {
            let Some(parent) = by_id.get(parent_id) else {
                return Err(BackupError::InvalidBranches);
            };
            if depth >= limit {
                return Err(BackupError::InvalidBranches);
            }
            visit(parent, by_id, numbers, ordered, depth + 1, limit)?;
        }
        let id = ordered.len() as u64 + 1;
        numbers.insert(message.id(), id);
        ordered.push(message);
        Ok(())
    }
    for message in &session.messages {
        visit(message, &by_id, &mut numbers, &mut ordered, 0, session.messages.len())?;
    }
    let id_of = |id: &str| -> Result<u64, BackupError> {
        numbers.get(id).copied().ok_or(BackupError::InvalidBranches)
    };
    let mut first_reply: HashMap<&str, &AssistantMessage> = HashMap::new();
    for message in &ordered {
        if let Message::Assistant(reply) = message
            && let Some(parent) = reply.parent_id.as_deref() {
                first_reply.entry(parent).or_insert(reply);
            }
    }
    let mut archive_messages = Vec::with_capacity(ordered.len());
    for message in &ordered {
        let parent_id = match message.parent_id() {
            Some(parent) => Some(Value::from(id_of(parent)?)),
            None => None,
        };
        let reply = match message {
            Message::Assistant(reply) => Some(reply),
            Message::User(_) => first_reply.get(message.id()).copied(),
        };
        let (role, status, fragments) = match message {
            Message::User(user) => {
                let files: Vec<Value> = user
                    .files
                    .iter()
                    .map(|file| {
                        let export_path = if file.is_image {
                            export_image(file).map(Value::String).unwrap_or(Value::Null)
                        } else {
                            Value::Null
                        };
                        json!({
                            "id": file.id,
                            "file_name": file.name,
                            "file_size": file.size,
                            "token_usage": null,
                            "inserted_at": timestamp_string(user.created_at),
                            "export_path": export_path,
                            "is_image": file.is_image,
                            "width": null,
                            "height": null,
                        })
                    })
                    .collect();
                let mut fragments = Vec::new();
                if !files.is_empty() {
                    fragments.push(json!({ "type": "FILE", "files": files }));
                }
                fragments.push(json!({ "type": "REQUEST", "content": user.content }));
                ("USER", "FINISHED", fragments)
            }
            Message::Assistant(reply) => {
                let status = archive_reply_status(reply);
                ("ASSISTANT", status, assistant_fragments(reply, locale))
            }
        };
        let accumulated = match message {
            Message::Assistant(reply) => context_tokens(reply),
            Message::User(_) => 0,
        };
        archive_messages.push(json!({
            "id": id_of(message.id())?,
            "parent_id": parent_id,
            "role": role,
            "status": status,
            "thinking_enabled": reply.and_then(|r| r.thinking).unwrap_or(false),
            "search_enabled": reply.and_then(|r| r.search).unwrap_or(false),
            "accumulated_token_usage": accumulated,
            "inserted_at": timestamp_string(message.created_at()),
            "fragments": fragments,
        }));
    }
    let current_id = visible_message_refs(session)
        .last()
        .and_then(|m| numbers.get(m.id()).copied())
        .unwrap_or(0);
    Ok(json!({
        "id": session.id,
        "title": if session.title.is_empty() { Value::Null } else { Value::String(session.title.clone()) },
        "pinned": session.pinned,
        "current_message_id": current_id,
        "inserted_at": timestamp_string(session.created_at),
        "updated_at": timestamp_string(session.updated_at),
        "messages": archive_messages,
    }))
}

pub(super) fn archive_reply_status(reply: &AssistantMessage) -> &'static str {
    if reply.stop_reason == Some(StopReason::Refusal) {
        return "CONTENT_FILTER";
    }
    match reply.status {
        ReplyStatus::Done => {
            if reply.stop_reason == Some(StopReason::MaxTokens) {
                "INCOMPLETE"
            } else {
                "FINISHED"
            }
        }
        ReplyStatus::Stopped => "INCOMPLETE",
        ReplyStatus::Error => "FAILED",
        ReplyStatus::Pending | ReplyStatus::Streaming => "WIP",
    }
}

pub(super) fn context_tokens(reply: &AssistantMessage) -> u64 {
    reply
        .usage
        .as_ref()
        .map(|usage| {
            usage.input_tokens
                + usage.cache_creation_input_tokens
                + usage.cache_read_input_tokens
                + usage.output_tokens
        })
        .unwrap_or(0)
}

pub(super) fn iso_or_null(value: Option<&str>) -> Value {
    value
        .and_then(parse_timestamp)
        .map(|ms| Value::String(timestamp_string(ms)))
        .unwrap_or(Value::Null)
}

pub(super) fn tool_fragments(tool: &ServerToolUseBlock, result: Option<&ReplyBlock>) -> Vec<Value> {
    match &tool.input {
        ServerToolInput::Search { queries, .. } => {
            let (status, items) = match result {
                Some(ReplyBlock::WebSearchToolResult(search)) => {
                    let failed = search
                        .content
                        .iter()
                        .any(|item| matches!(item, WebSearchItem::Error { .. }));
                    (
                        if failed { "FAILED" } else { "FINISHED" },
                        search.content.as_slice(),
                    )
                }
                _ => ("WIP", &[][..]),
            };
            let results: Vec<Value> = items
                .iter()
                .filter_map(|item| match item {
                    WebSearchItem::Result {
                        url,
                        title,
                        snippet,
                        site_name,
                        site_icon,
                        page_age,
                        ..
                    } => Some(json!({
                        "url": url,
                        "title": title,
                        "snippet": snippet.as_deref().unwrap_or(""),
                        "published_at": iso_or_null(page_age.as_deref()),
                        "site_name": site_name,
                        "site_icon": site_icon,
                    })),
                    WebSearchItem::Error { .. } => None,
                })
                .collect();
            vec![json!({
                "type": "TOOL_SEARCH",
                "queries": queries,
                "status": status,
                "results": results,
            })]
        }
        ServerToolInput::ReadLink { url } => {
            if let Some(ReplyBlock::WebFetchToolResult(fetch)) = result
                && fetch.kind == ServerToolKind::ReadLink
                    && let WebFetchContent::Result {
                        url: fetch_url,
                        title,
                        ..
                    } = &fetch.content
                        && let Some(signature) = fetch.signature.as_deref().filter(|s| !s.trim().is_empty()) {
                            let effective = if !fetch_url.is_empty() {
                                fetch_url.as_str()
                            } else {
                                url.as_str()
                            };
                            let mut item = Map::new();
                            if !effective.is_empty() {
                                item.insert("url".into(), Value::String(effective.to_owned()));
                            }
                            item.insert("title".into(), title.clone().map(Value::String).unwrap_or(Value::Null));
                            item.insert("signature".into(), Value::String(signature.to_owned()));
                            return vec![json!({
                                "type": "READ_LINK",
                                "results": [Value::Object(item)],
                            })];
                        }
            Vec::new()
        }
        ServerToolInput::FindInPage { .. } | ServerToolInput::OpenPage { .. } => {
            // Only fetch results carry page metadata in the local model.
            let (content, page) = match result {
                Some(ReplyBlock::WebFetchToolResult(fetch)) => match &fetch.content {
                    WebFetchContent::Result {
                        url,
                        title,
                        published_at,
                        ..
                    } => (
                        None,
                        Some((url.as_str(), title.as_deref(), published_at.as_deref())),
                    ),
                    WebFetchContent::Error { .. } => (Some(()), None),
                },
                _ => (None, None),
            };
            let status = if content.is_none() && page.is_none() {
                "WIP"
            } else if page.is_some() {
                "FINISHED"
            } else {
                "FAILED"
            };
            match &tool.input {
                ServerToolInput::FindInPage { pattern, .. } => vec![json!({
                    "type": "TOOL_FIND",
                    "status": status,
                    "pattern": pattern,
                })],
                ServerToolInput::OpenPage { url } => {
                    let effective_url = if !url.is_empty() {
                        Some(url.as_str())
                    } else {
                        page.map(|p| p.0).filter(|u| !u.is_empty())
                    };
                    let title = page.and_then(|p| p.1);
                    let published_at = page.and_then(|p| p.2);
                    vec![json!({
                        "type": "TOOL_OPEN",
                        "status": status,
                        "url": effective_url,
                        "title": title,
                        "snippet": if page.is_some() { Value::String(String::new()) } else { Value::Null },
                        "site_name": null,
                        "published_at": if page.is_some() { iso_or_null(published_at) } else { Value::Null },
                    })]
                }
                _ => Vec::new(),
            }
        }
    }
}

pub(super) fn assistant_fragments(reply: &AssistantMessage, locale: Locale) -> Vec<Value> {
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
    let used_web = reply
        .blocks
        .iter()
        .any(|block| matches!(block, ReplyBlock::ServerToolUse(_)));
    let mut fragments: Vec<Value> = Vec::new();
    let mut response: Option<(bool, String)> = None; // (is_template, content)
    let flush = |fragments: &mut Vec<Value>, response: &mut Option<(bool, String)>| {
        if let Some((is_template, content)) = response.take() {
            fragments.push(json!({
                "type": if is_template { "TEMPLATE_RESPONSE" } else { "RESPONSE" },
                "content": content,
            }));
        }
    };
    for block in &reply.blocks {
        if let ReplyBlock::Text {
            text,
            is_template,
            ..
        } = block
        {
            let content = if used_web {
                strip_citations(text)
            } else {
                text.clone()
            };
            match response.as_mut() {
                Some((current_template, current))
                    if *current_template == *is_template =>
                {
                    current.push_str(&content);
                }
                Some(_) => {
                    flush(&mut fragments, &mut response);
                    response = Some((*is_template, content));
                }
                None => response = Some((*is_template, content)),
            }
            continue;
        }
        let converted: Vec<Value> = match block {
            ReplyBlock::Thinking {
                thinking,
                started_at,
                ended_at,
                elapsed_seconds,
                ..
            } => {
                if thinking.is_empty() {
                    Vec::new()
                } else {
                    let elapsed = elapsed_seconds.or_else(|| match (started_at, ended_at) {
                        (Some(start), Some(end)) => Some((end - start) as f64 / 1000.0),
                        _ => None,
                    });
                    vec![json!({
                        "type": "THINK",
                        "content": thinking,
                        "elapsed_secs": elapsed,
                    })]
                }
            }
            ReplyBlock::ServerToolUse(tool) => {
                tool_fragments(tool, results.get(tool.id.as_str()).copied())
            }
            _ => Vec::new(),
        };
        if !converted.is_empty() {
            flush(&mut fragments, &mut response);
            fragments.extend(converted);
        }
    }
    flush(&mut fragments, &mut response);
    let has_template = reply.blocks.iter().any(|block| {
        matches!(
            block,
            ReplyBlock::Text {
                is_template: true,
                ..
            }
        )
    });
    if ((reply.status == ReplyStatus::Error && reply.error.is_some())
        || (!has_template && reply.stop_reason == Some(StopReason::Refusal)))
        && let Some(notice) = describe_reply(reply, locale) {
            fragments.push(json!({
                "type": "TEMPLATE_RESPONSE",
                "content": notice.text,
            }));
        }
    fragments
}

fn index_entry(session_file: &Value) -> Value {
    json!({
        "id": session_file["id"],
        "title": session_file["title"],
        "pinned": session_file["pinned"],
        "message_count": session_file["messages"].as_array().map(Vec::len).unwrap_or(0),
        "inserted_at": session_file["inserted_at"],
        "updated_at": session_file["updated_at"],
    })
}

/// Writes the ZIP v3 archive deterministically in the expected order.
pub fn write_archive(
    sessions: &[Session],
    locale: Locale,
    mut load_image: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<u8>, BackupError> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    let write_json = |zip: &mut ZipWriter<Cursor<Vec<u8>>>,
                      name: &str,
                      value: &Value|
     -> Result<(), BackupError> {
        zip.start_file(name, options)
            .map_err(|error| BackupError::Io(error.to_string()))?;
        let bytes = serde_json::to_vec(value).map_err(|error| BackupError::Io(error.to_string()))?;
        zip.write_all(&bytes)
            .map_err(|error| BackupError::Io(error.to_string()))
    };
    write_json(
        &mut zip,
        MANIFEST_PATH,
        &json!({ "export_format_version": EXPORT_FORMAT_VERSION }),
    )?;
    let mut all_images: Vec<(String, String)> = Vec::new();
    let mut seen_image_paths: HashSet<String> = HashSet::new();
    let mut index: Vec<Value> = Vec::new();
    let mut originals: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    for session in sessions {
        let data = to_session_file(session, locale, &mut |file| {
            if !file.is_image {
                return None;
            }
            if !originals.contains_key(&file.id) {
                originals.insert(file.id.clone(), load_image(&file.id));
            }
            originals.get(&file.id).and_then(Option::as_ref)?;
            let path = image_path(&session.id, &file.id, &file.name);
            if seen_image_paths.insert(path.clone()) {
                all_images.push((path.clone(), file.id.clone()));
            }
            Some(path)
        })?;
        write_json(&mut zip, &session_path(&session.id), &data)?;
        index.push(index_entry(&data));
    }
    write_json(&mut zip, INDEX_PATH, &Value::Array(index))?;
    for (path, id) in all_images {
        let Some(bytes) = originals.get(&id).and_then(Option::as_ref) else {
            continue;
        };
        zip.start_file(path, options)
            .map_err(|error| BackupError::Io(error.to_string()))?;
        zip.write_all(bytes)
            .map_err(|error| BackupError::Io(error.to_string()))?;
    }
    let cursor = zip
        .finish()
        .map_err(|error| BackupError::Io(error.to_string()))?;
    Ok(cursor.into_inner())
}

