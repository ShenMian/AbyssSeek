use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::types::{
    AssistantMessage, ContentBlockDelta, FileAttachment, Message, MessageStreamEvent, OutputBlockStart,
    ReplyBlock, ReplyError, ReplyStatus, ServerToolKind, ServerToolUseBlock, StopReason,
    UserMessage, WebFetchContent, WebFetchToolResultBlock,
};

fn file_blocks(files: &[FileAttachment]) -> Vec<Value> {
    files
        .iter()
        .filter_map(|file| {
            let server_id = file.server_id.as_deref()?;
            Some(json!({
                "type": if file.is_image { "image" } else { "document" },
                "source": { "type": "file", "file_id": server_id }
            }))
        })
        .collect()
}

fn has_file_blocks(files: &[FileAttachment]) -> bool {
    files.iter().any(|file| file.server_id.is_some())
}

fn to_user_param(user: &UserMessage) -> Value {
    let blocks = file_blocks(&user.files);
    if blocks.is_empty() {
        json!({ "role": "user", "content": user.content })
    } else {
        let mut content = blocks;
        if !user.content.is_empty() {
            content.push(json!({ "type": "text", "text": user.content }));
        }
        json!({ "role": "user", "content": content })
    }
}

fn server_tool_use_param(block: &ServerToolUseBlock) -> Value {
    json!({
        "type": "server_tool_use",
        "id": block.id,
        "name": block.name,
        "input": block.input,
        "kind": block.kind,
    })
}

fn web_fetch_result_param(block: &WebFetchToolResultBlock) -> Value {
    let content = match &block.content {
        WebFetchContent::Result {
            url,
            title,
            published_at,
            data,
        } => json!({
            "type": "web_fetch_result",
            "url": url,
            "content": {
                "type": "document",
                "source": { "type": "text", "media_type": "text/plain", "data": data },
                "title": title,
            },
            "published_at": published_at,
        }),
        WebFetchContent::Error { error_code } => json!({
            "type": "web_fetch_tool_result_error",
            "error_code": error_code,
        }),
    };
    let mut value = json!({
        "type": "web_fetch_tool_result",
        "tool_use_id": block.tool_use_id,
        "content": content,
        "kind": block.kind,
    });
    if let Some(signature) = &block.signature {
        value["signature"] = Value::String(signature.clone());
    }
    value
}

fn to_assistant_param(
    reply: &AssistantMessage,
    prefix: bool,
    thinking: bool,
) -> Option<Value> {
    let mut content: Vec<Value> = Vec::new();
    let unsigned: HashSet<&str> = reply
        .blocks
        .iter()
        .filter_map(|block| match block {
            ReplyBlock::WebFetchToolResult(fetch)
                if fetch.kind == ServerToolKind::ReadLink
                    && matches!(fetch.content, WebFetchContent::Result { .. })
                    && fetch.signature.as_deref().is_none_or(|s| s.trim().is_empty()) =>
            {
                Some(fetch.tool_use_id.as_str())
            }
            _ => None,
        })
        .collect();
    let flush_text = |content: &mut Vec<Value>, text: &mut Option<String>| {
        if let Some(current) = text.take() {
            content.push(json!({ "type": "text", "text": current }));
        }
    };
    let mut text: Option<String> = None;
    for block in &reply.blocks {
        if prefix
            && thinking
            && let ReplyBlock::Thinking { thinking, .. } = block
            && thinking.trim().is_empty()
        {
            continue;
        }
        match block {
            ReplyBlock::Text { text: body, .. } => {
                if let Some(current) = text.as_mut() {
                    current.push_str(body);
                } else {
                    let previous_is_text = content
                        .last()
                        .and_then(|value| value.get("type"))
                        .and_then(Value::as_str)
                        == Some("text");
                    let mut next = String::new();
                    if previous_is_text {
                        next.push_str("\n\n");
                    }
                    next.push_str(body);
                    text = Some(next);
                }
            }
            ReplyBlock::Thinking {
                thinking: body,
                signature,
                ..
            } => {
                flush_text(&mut content, &mut text);
                if prefix && thinking {
                    content.push(json!({
                        "type": "thinking",
                        "thinking": body,
                        "signature": signature.as_deref().unwrap_or(""),
                    }));
                }
            }
            ReplyBlock::ServerToolUse(tool) => {
                flush_text(&mut content, &mut text);
                if tool.kind == ServerToolKind::ReadLink && !unsigned.contains(tool.id.as_str()) {
                    content.push(server_tool_use_param(tool));
                }
            }
            ReplyBlock::WebFetchToolResult(fetch) => {
                flush_text(&mut content, &mut text);
                if fetch.kind == ServerToolKind::ReadLink
                    && !unsigned.contains(fetch.tool_use_id.as_str())
                {
                    content.push(web_fetch_result_param(fetch));
                }
            }
            ReplyBlock::WebSearchToolResult(_) => {
                flush_text(&mut content, &mut text);
            }
        }
    }
    flush_text(&mut content, &mut text);
    content.retain(|block| {
        !(block.get("type").and_then(Value::as_str) == Some("text")
            && block.get("text").and_then(Value::as_str) == Some(""))
    });
    if content.is_empty() && prefix {
        return None;
    }
    Some(json!({ "role": "assistant", "content": content }))
}

fn is_usable_reply(message: &Message) -> Option<&AssistantMessage> {
    let Message::Assistant(reply) = message else {
        return None;
    };
    if !matches!(reply.status, ReplyStatus::Done | ReplyStatus::Stopped)
        || reply.stop_reason == Some(StopReason::Refusal)
        || reply.blocks.iter().any(|block| {
            matches!(
                block,
                ReplyBlock::Text {
                    is_template: true,
                    ..
                }
            )
        })
        || !reply.blocks.iter().any(|block| {
            matches!(block, ReplyBlock::Text { text, .. } if !text.is_empty())
        })
    {
        return None;
    }
    Some(reply)
}

/// Pairs of a question immediately followed by a usable reply.
pub fn get_context_rounds(history: &[Message]) -> Vec<(&UserMessage, &AssistantMessage)> {
    let mut rounds = Vec::new();
    let mut index = 0;
    while index + 1 < history.len() {
        if let (Message::User(user), reply) = (&history[index], &history[index + 1])
            && let Some(reply) = is_usable_reply(reply) {
                rounds.push((user, reply));
                index += 2;
                continue;
            }
        index += 1;
    }
    rounds
}

/// Builds the `messages` array for a Messages API request.
pub fn to_request_messages(
    history: &[Message],
    question: &UserMessage,
    prefix: Option<&AssistantMessage>,
    thinking: bool,
    latest_reminder: Option<&str>,
) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut previous_reminder: Option<String> = None;
    fn append_reminder(
        messages: &mut Vec<Value>,
        previous: &mut Option<String>,
        reminder: Option<&str>,
    ) {
        if let Some(reminder) = reminder.filter(|r| !r.is_empty())
            && previous.as_deref() != Some(reminder) {
                messages.push(json!({ "role": "latest_reminder", "content": reminder }));
                *previous = Some(reminder.to_owned());
            }
    }
    for (user, reply) in get_context_rounds(history) {
        if user.content.is_empty() && !has_file_blocks(&user.files) {
            continue;
        }
        append_reminder(
            &mut messages,
            &mut previous_reminder,
            reply.latest_reminder.as_deref(),
        );
        messages.push(to_user_param(user));
        if let Some(param) = to_assistant_param(reply, false, false) {
            messages.push(param);
        }
    }
    append_reminder(&mut messages, &mut previous_reminder, latest_reminder);
    messages.push(to_user_param(question));
    if let Some(prefix) = prefix.filter(|p| p.prefix)
        && let Some(assistant) = to_assistant_param(prefix, true, thinking) {
            let has_content = assistant["content"].as_array().is_some_and(|blocks| {
                blocks.iter().any(|block| match block["type"].as_str() {
                    Some("text") => block["text"].as_str().is_some_and(|t| !t.trim().is_empty()),
                    Some("thinking") => block["thinking"]
                        .as_str()
                        .is_some_and(|t| !t.trim().is_empty()),
                    _ => false,
                })
            });
            if has_content {
                messages.push(assistant);
            }
        }
    messages
}

pub fn apply_event(
    reply: &mut AssistantMessage,
    event: &MessageStreamEvent,
    now: i64,
    block_indexes: &mut HashMap<u32, usize>,
) {
    if reply.status != ReplyStatus::Streaming {
        reply.status = ReplyStatus::Streaming;
    }
    match event {
        MessageStreamEvent::MessageStart { usage, .. } => {
            if usage.is_some() {
                reply.usage = usage.clone();
            }
        }
        MessageStreamEvent::ContentBlockStart { index, block } => {
            block_indexes.remove(index);
            let converted = match block {
                OutputBlockStart::Text { text, citations } => Some(ReplyBlock::Text {
                    text: text.clone(),
                    citations: citations.clone(),
                    is_template: false,
                }),
                OutputBlockStart::Thinking {
                    thinking,
                    signature,
                } => Some(ReplyBlock::Thinking {
                    thinking: thinking.clone(),
                    signature: signature.clone(),
                    started_at: Some(now),
                    ended_at: None,
                    elapsed_seconds: None,
                }),
                OutputBlockStart::ServerToolUse(tool) => {
                    Some(ReplyBlock::ServerToolUse(tool.clone()))
                }
                OutputBlockStart::WebSearchToolResult(result) => {
                    Some(ReplyBlock::WebSearchToolResult(result.clone()))
                }
                OutputBlockStart::WebFetchToolResult(result) => {
                    Some(ReplyBlock::WebFetchToolResult(result.clone()))
                }
                OutputBlockStart::ToolUse => {
                    reply.prefix = false;
                    None
                }
            };
            if let Some(converted) = converted {
                block_indexes.insert(*index, reply.blocks.len());
                reply.blocks.push(converted);
            }
        }
        MessageStreamEvent::ContentBlockDelta { index, delta } => {
            let Some(&target) = block_indexes.get(index) else {
                return;
            };
            let Some(block) = reply.blocks.get_mut(target) else {
                return;
            };
            match (block, delta) {
                (ReplyBlock::Text { text, .. }, ContentBlockDelta::TextDelta(chunk)) => {
                    text.push_str(chunk);
                }
                (ReplyBlock::Thinking { thinking, .. }, ContentBlockDelta::ThinkingDelta(chunk)) => {
                    thinking.push_str(chunk);
                }
                (
                    ReplyBlock::Thinking { signature, .. },
                    ContentBlockDelta::SignatureDelta(chunk),
                ) => {
                    signature.get_or_insert_with(String::new).push_str(chunk);
                }
                (
                    ReplyBlock::Text { citations, .. },
                    ContentBlockDelta::CitationsDelta(citation),
                ) => {
                    citations.push(citation.clone());
                }
                _ => {}
            }
        }
        MessageStreamEvent::ContentBlockStop { index } => {
            if let Some(target) = block_indexes.remove(index)
                && let Some(ReplyBlock::Thinking {
                    started_at: Some(_),
                    ended_at,
                    ..
                }) = reply.blocks.get_mut(target)
                    && ended_at.is_none() {
                        *ended_at = Some(now);
                    }
        }
        MessageStreamEvent::MessageDelta {
            stop_reason,
            stop_details,
            usage,
            ..
        } => {
            reply.stop_reason = Some(*stop_reason);
            reply.stop_details = stop_details.clone();
            if usage.is_some() {
                reply.usage = usage.clone();
            }
        }
        MessageStreamEvent::MessageStop => {}
    }
}

pub fn settle_reply(
    reply: &AssistantMessage,
    status: ReplyStatus,
    now: i64,
    error: Option<ReplyError>,
) -> AssistantMessage {
    let mut next = reply.clone();
    next.status = status;
    next.error = error;
    let refused = next.stop_reason == Some(StopReason::Refusal);
    next.blocks = next
        .blocks
        .into_iter()
        .filter_map(|block| {
            if refused && matches!(block, ReplyBlock::Thinking { .. } | ReplyBlock::Text { .. }) {
                return None;
            }
            match block {
                ReplyBlock::Thinking {
                    thinking,
                    signature,
                    started_at: Some(start),
                    ended_at: None,
                    elapsed_seconds,
                } => Some(ReplyBlock::Thinking {
                    thinking,
                    signature,
                    started_at: Some(start),
                    ended_at: Some(now),
                    elapsed_seconds,
                }),
                other => Some(other),
            }
        })
        .collect();
    next
}

/// Concatenated text blocks of a reply.
#[cfg(test)]
pub fn get_reply_text(reply: &AssistantMessage) -> String {
    let mut text = String::new();
    for block in &reply.blocks {
        if let ReplyBlock::Text { text: body, .. } = block {
            text.push_str(body);
        }
    }
    text
}

pub fn can_continue_reply(reply: &AssistantMessage) -> bool {
    if !reply.prefix
        || matches!(reply.stop_reason, Some(StopReason::Refusal | StopReason::ToolUse))
        || reply.blocks.iter().any(|block| {
            matches!(
                block,
                ReplyBlock::ServerToolUse(_)
                    | ReplyBlock::WebSearchToolResult(_)
                    | ReplyBlock::WebFetchToolResult(_)
                    | ReplyBlock::Text {
                        is_template: true,
                        ..
                    }
            )
        })
    {
        return false;
    }
    reply.status == ReplyStatus::Stopped
        || (reply.status == ReplyStatus::Done && reply.stop_reason == Some(StopReason::MaxTokens))
}

pub fn template_text(reply: &AssistantMessage) -> String {
    let mut out = String::new();
    for block in &reply.blocks {
        if let ReplyBlock::Text {
            text,
            is_template: true,
            ..
        } = block
        {
            out.push_str(text);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{ServerToolInput, TextCitation};
    use crate::domain::types::{MessageUsage, WebSearchToolResultBlock};

    fn user(id: &str, content: &str) -> UserMessage {
        UserMessage {
            id: id.into(),
            created_at: 0,
            content: content.into(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: None,
        }
    }

    fn assistant(id: &str, content: &str) -> AssistantMessage {
        AssistantMessage {
            id: id.into(),
            created_at: 0,
            model: Some(crate::domain::types::ChatModel::DeepseekFlash),
            thinking: Some(true),
            search: Some(false),
            latest_reminder: Some("2026-12-14, Monday, , Web, English".into()),
            prefix: true,
            status: ReplyStatus::Done,
            blocks: vec![
                ReplyBlock::Thinking {
                    thinking: "think".into(),
                    signature: Some("sig".into()),
                    started_at: None,
                    ended_at: None,
                    elapsed_seconds: None,
                },
                ReplyBlock::Text {
                    text: content.into(),
                    citations: vec![],
                    is_template: false,
                },
            ],
            stop_reason: Some(StopReason::EndTurn),
            stop_details: None,
            usage: None,
            error: None,
            parent_id: None,
            selected_child_id: None,
        }
    }

    #[test]
    fn builds_context_with_reminder() {
        let history = vec![
            Message::User(user("u1", "hi")),
            Message::Assistant(assistant("a1", "hello")),
        ];
        let question = user("u2", "next");
        let messages = to_request_messages(
            &history,
            &question,
            None,
            false,
            Some("2026-12-14, Monday, , Web, English"),
        );
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["role"], "latest_reminder");
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[2]["role"], "assistant");
        // Historical thinking is omitted.
        assert_eq!(messages[2]["content"][0]["type"], "text");
        assert_eq!(messages[2]["content"][0]["text"], "hello");
        // Same reminder is not repeated.
        assert_eq!(messages[3]["role"], "user");
    }

    #[test]
    fn applies_streaming_events() {
        let mut reply = AssistantMessage::default();
        let mut indexes = HashMap::new();
        apply_event(
            &mut reply,
            &MessageStreamEvent::MessageStart {
                message_id: "m".into(),
                model: "deepseek-flash".into(),
                usage: Some(MessageUsage {
                    output_tokens: 0,
                    ..Default::default()
                }),
            },
            10,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::Text {
                    text: String::new(),
                    citations: vec![],
                },
            },
            11,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 0,
                delta: ContentBlockDelta::TextDelta("你好".into()),
            },
            12,
            &mut indexes,
        );
        assert_eq!(get_reply_text(&reply), "你好");
        assert_eq!(reply.status, ReplyStatus::Streaming);
    }

    #[test]
    fn refusal_drops_text_and_thinking() {
        let mut reply = assistant("a1", "secret");
        reply.stop_reason = Some(StopReason::Refusal);
        let settled = settle_reply(&reply, ReplyStatus::Done, 100, None);
        assert!(settled.blocks.is_empty());
    }

    #[test]
    fn builds_request_messages_with_files_and_reminders() {
        let mut file_user = user("u_file", "see");
        file_user.files = vec![
            FileAttachment {
                id: "f1".into(),
                server_id: Some("srv1".into()),
                image_size_checked: true,
                name: "a.png".into(),
                size: 3,
                is_image: true,
                mime_type: "image/png".into(),
            },
            FileAttachment {
                id: "f2".into(),
                server_id: None,
                image_size_checked: false,
                name: "b.txt".into(),
                size: 1,
                is_image: false,
                mime_type: "text/plain".into(),
            },
        ];
        let mut reply = assistant("a1", "hello");
        reply.latest_reminder = Some("R1".into());
        let mut question = user("q", "");
        question.files = vec![FileAttachment {
            id: "d1".into(),
            server_id: Some("doc1".into()),
            image_size_checked: false,
            name: "a.pdf".into(),
            size: 5,
            is_image: false,
            mime_type: "application/pdf".into(),
        }];
        let history = vec![
            Message::User(user("u_empty", "")),
            Message::Assistant(assistant("a_skip", "ignored")),
            Message::User(file_user),
            Message::Assistant(reply),
        ];
        let messages = to_request_messages(&history, &question, None, false, Some("R1"));
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0], json!({"role": "latest_reminder", "content": "R1"}));
        assert_eq!(
            messages[1],
            json!({
                "role": "user",
                "content": [
                    {"type": "image", "source": {"type": "file", "file_id": "srv1"}},
                    {"type": "text", "text": "see"}
                ]
            })
        );
        assert_eq!(
            messages[2],
            json!({"role": "assistant", "content": [{"type": "text", "text": "hello"}]})
        );
        assert_eq!(
            messages[3],
            json!({
                "role": "user",
                "content": [{"type": "document", "source": {"type": "file", "file_id": "doc1"}}]
            })
        );
    }

    #[test]
    fn skips_unusable_history_replies() {
        let with_blocks = |id: &str, blocks: Vec<ReplyBlock>| {
            let mut reply = assistant(id, "");
            reply.blocks = blocks;
            reply
        };
        let template = with_blocks(
            "a_template",
            vec![ReplyBlock::Text {
                text: "T".into(),
                citations: Vec::new(),
                is_template: true,
            }],
        );
        let no_text = with_blocks(
            "a_thinking",
            vec![ReplyBlock::Thinking {
                thinking: "x".into(),
                signature: None,
                started_at: None,
                ended_at: None,
                elapsed_seconds: None,
            }],
        );
        let mut pending = assistant("a_pending", "ok");
        pending.status = ReplyStatus::Pending;
        let mut streaming = assistant("a_streaming", "ok");
        streaming.status = ReplyStatus::Streaming;
        let mut error = assistant("a_error", "ok");
        error.status = ReplyStatus::Error;
        let mut refused = assistant("a_refused", "ok");
        refused.stop_reason = Some(StopReason::Refusal);
        let mut stopped = assistant("a_stopped", "ok");
        stopped.status = ReplyStatus::Stopped;

        let history = vec![
            Message::User(user("u1", "a")),
            Message::Assistant(template),
            Message::User(user("u2", "b")),
            Message::Assistant(no_text),
            Message::User(user("u3", "c")),
            Message::Assistant(pending),
            Message::User(user("u4", "d")),
            Message::Assistant(streaming),
            Message::User(user("u5", "e")),
            Message::Assistant(error),
            Message::User(user("u6", "f")),
            Message::Assistant(refused),
            Message::User(user("u7", "g")),
            Message::Assistant(stopped),
        ];
        let rounds = get_context_rounds(&history);
        assert_eq!(rounds.len(), 1);
        assert_eq!(rounds[0].0.id, "u7");
        assert_eq!(rounds[0].1.id, "a_stopped");
    }

    #[test]
    fn to_request_messages_handles_prefix_blocks_and_unsigned_links() {
        let citation = TextCitation {
            url: "https://example.com".into(),
            title: Some("Example".into()),
            cited_text: "quote".into(),
            encrypted_index: "idx".into(),
        };
        let mut prefix = assistant("p1", "answer");
        prefix.blocks = vec![
            ReplyBlock::Thinking {
                thinking: "   ".into(),
                signature: Some("empty".into()),
                started_at: None,
                ended_at: None,
                elapsed_seconds: None,
            },
            ReplyBlock::Thinking {
                thinking: "plan".into(),
                signature: Some("sig".into()),
                started_at: Some(1),
                ended_at: Some(2),
                elapsed_seconds: None,
            },
            ReplyBlock::Text {
                text: "answer".into(),
                citations: vec![citation],
                is_template: false,
            },
            ReplyBlock::ServerToolUse(ServerToolUseBlock {
                id: "u1".into(),
                name: "deepseek_read_url".into(),
                input: ServerToolInput::ReadLink {
                    url: "https://unsigned.example".into(),
                },
                kind: ServerToolKind::ReadLink,
            }),
            ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                tool_use_id: "u1".into(),
                kind: ServerToolKind::ReadLink,
                content: WebFetchContent::Result {
                    url: "https://unsigned.example".into(),
                    title: Some("Unsigned".into()),
                    published_at: None,
                    data: "x".into(),
                },
                signature: None,
            }),
            ReplyBlock::ServerToolUse(ServerToolUseBlock {
                id: "s1".into(),
                name: "deepseek_read_url".into(),
                input: ServerToolInput::ReadLink {
                    url: "https://signed.example".into(),
                },
                kind: ServerToolKind::ReadLink,
            }),
            ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                tool_use_id: "s1".into(),
                kind: ServerToolKind::ReadLink,
                content: WebFetchContent::Result {
                    url: "https://signed.example".into(),
                    title: Some("Signed".into()),
                    published_at: Some("2025-01-01".into()),
                    data: "y".into(),
                },
                signature: Some("fsig".into()),
            }),
            ReplyBlock::ServerToolUse(ServerToolUseBlock {
                id: "search1".into(),
                name: "deepseek_web_search".into(),
                input: ServerToolInput::Search {
                    query: None,
                    queries: vec!["q".into()],
                },
                kind: ServerToolKind::Search,
            }),
        ];
        let messages = to_request_messages(&[], &user("q", "question"), Some(&prefix), true, None);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
        let content = messages[1]["content"].as_array().unwrap();
        assert_eq!(content.len(), 4);
        assert_eq!(
            content[0],
            json!({"type": "thinking", "thinking": "plan", "signature": "sig"})
        );
        assert_eq!(
            content[1],
            json!({"type": "text", "text": "answer"})
        );
        assert_eq!(content[2]["type"], "server_tool_use");
        assert_eq!(content[2]["id"], "s1");
        assert_eq!(content[3]["type"], "web_fetch_tool_result");
        assert_eq!(content[3]["tool_use_id"], "s1");
        assert_eq!(content[3]["signature"], "fsig");

        let without_thinking =
            to_request_messages(&[], &user("q", "question"), Some(&prefix), false, None);
        let content = without_thinking[1]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "text");

        let mut non_prefix = prefix.clone();
        non_prefix.prefix = false;
        let only_question =
            to_request_messages(&[], &user("q", "question"), Some(&non_prefix), true, None);
        assert_eq!(only_question.len(), 1);
        assert_eq!(only_question[0]["role"], "user");
    }

    #[test]
    fn applies_all_streaming_event_variants() {
        let mut reply = AssistantMessage::default();
        let mut indexes = HashMap::new();
        apply_event(
            &mut reply,
            &MessageStreamEvent::MessageStart {
                message_id: "m".into(),
                model: "deepseek-flash".into(),
                usage: Some(MessageUsage {
                    input_tokens: 1,
                    output_tokens: 2,
                    ..Default::default()
                }),
            },
            50,
            &mut indexes,
        );
        assert_eq!(reply.status, ReplyStatus::Streaming);
        assert_eq!(reply.usage.as_ref().unwrap().input_tokens, 1);
        apply_event(
            &mut reply,
            &MessageStreamEvent::MessageStart {
                message_id: "m".into(),
                model: "deepseek-flash".into(),
                usage: None,
            },
            60,
            &mut indexes,
        );
        assert_eq!(reply.usage.as_ref().unwrap().input_tokens, 1);

        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::Text {
                    text: String::new(),
                    citations: Vec::new(),
                },
            },
            70,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 0,
                delta: ContentBlockDelta::TextDelta("hi".into()),
            },
            71,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 0,
                delta: ContentBlockDelta::CitationsDelta(TextCitation {
                    url: "https://example.com".into(),
                    title: None,
                    cited_text: "quote".into(),
                    encrypted_index: "enc".into(),
                }),
            },
            72,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 0,
                delta: ContentBlockDelta::ThinkingDelta("mismatch".into()),
            },
            73,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 1,
                block: OutputBlockStart::Thinking {
                    thinking: String::new(),
                    signature: None,
                },
            },
            100,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 1,
                delta: ContentBlockDelta::ThinkingDelta("think".into()),
            },
            110,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 1,
                delta: ContentBlockDelta::SignatureDelta("sig".into()),
            },
            120,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStop { index: 1 },
            250,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockDelta {
                index: 9,
                delta: ContentBlockDelta::TextDelta("ignored".into()),
            },
            260,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStop { index: 9 },
            261,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 2,
                block: OutputBlockStart::ToolUse,
            },
            262,
            &mut indexes,
        );
        let tool = ServerToolUseBlock {
            id: "t1".into(),
            name: "deepseek_web_search".into(),
            input: ServerToolInput::Search {
                query: Some("q".into()),
                queries: vec!["q".into()],
            },
            kind: ServerToolKind::Search,
        };
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 3,
                block: OutputBlockStart::ServerToolUse(tool.clone()),
            },
            263,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 4,
                block: OutputBlockStart::WebSearchToolResult(WebSearchToolResultBlock {
                    tool_use_id: "t1".into(),
                    content: Vec::new(),
                    kind: ServerToolKind::Search,
                }),
            },
            264,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::ContentBlockStart {
                index: 5,
                block: OutputBlockStart::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "r1".into(),
                    kind: ServerToolKind::ReadLink,
                    content: WebFetchContent::Error {
                        error_code: "x".into(),
                    },
                    signature: None,
                }),
            },
            265,
            &mut indexes,
        );
        apply_event(
            &mut reply,
            &MessageStreamEvent::MessageDelta {
                stop_reason: StopReason::MaxTokens,
                stop_details: Some(json!({"reason": "limit"})),
                title: Some("ignored title".into()),
                usage: Some(MessageUsage {
                    output_tokens: 5,
                    ..Default::default()
                }),
            },
            300,
            &mut indexes,
        );
        apply_event(&mut reply, &MessageStreamEvent::MessageStop, 301, &mut indexes);

        assert!(!reply.prefix);
        assert_eq!(reply.stop_reason, Some(StopReason::MaxTokens));
        assert_eq!(reply.stop_details, Some(json!({"reason": "limit"})));
        assert_eq!(reply.usage.as_ref().unwrap().output_tokens, 5);
        assert_eq!(reply.blocks.len(), 5);
        match &reply.blocks[0] {
            ReplyBlock::Text { text, citations, .. } => {
                assert_eq!(text, "hi");
                assert_eq!(citations.len(), 1);
            }
            other => panic!("unexpected block: {other:?}"),
        }
        match &reply.blocks[1] {
            ReplyBlock::Thinking {
                thinking,
                signature,
                started_at,
                ended_at,
                ..
            } => {
                assert_eq!(thinking, "think");
                assert_eq!(signature.as_deref(), Some("sig"));
                assert_eq!(*started_at, Some(100));
                assert_eq!(*ended_at, Some(250));
            }
            other => panic!("unexpected block: {other:?}"),
        }
        assert!(matches!(
            &reply.blocks[2],
            ReplyBlock::ServerToolUse(block) if block.id == "t1"
        ));
        assert!(matches!(
            &reply.blocks[3],
            ReplyBlock::WebSearchToolResult(block) if block.tool_use_id == "t1"
        ));
        assert!(matches!(
            &reply.blocks[4],
            ReplyBlock::WebFetchToolResult(block) if block.tool_use_id == "r1"
        ));
    }

    #[test]
    fn settles_thinking_end_and_continuation_rules() {
        let mut reply = assistant("a1", "hi");
        reply.blocks.insert(
            0,
            ReplyBlock::Thinking {
                thinking: "plan".into(),
                signature: None,
                started_at: Some(10),
                ended_at: None,
                elapsed_seconds: Some(1.5),
            },
        );
        reply.blocks.push(ReplyBlock::ServerToolUse(ServerToolUseBlock {
            id: "t1".into(),
            name: "deepseek_web_search".into(),
            input: ServerToolInput::Search {
                query: None,
                queries: Vec::new(),
            },
            kind: ServerToolKind::Search,
        }));
        let error = ReplyError {
            kind: crate::domain::types::ApiErrorKind::Http,
            message: "err".into(),
            status: Some(500),
            local_key: None,
            local_param: None,
            retryable: None,
        };
        let settled = settle_reply(&reply, ReplyStatus::Stopped, 500, Some(error.clone()));
        assert_eq!(settled.status, ReplyStatus::Stopped);
        assert_eq!(settled.error, Some(error));
        match &settled.blocks[0] {
            ReplyBlock::Thinking {
                started_at,
                ended_at,
                elapsed_seconds,
                ..
            } => {
                assert_eq!(*started_at, Some(10));
                assert_eq!(*ended_at, Some(500));
                assert_eq!(*elapsed_seconds, Some(1.5));
            }
            other => panic!("unexpected block: {other:?}"),
        }

        let mut refused = reply.clone();
        refused.stop_reason = Some(StopReason::Refusal);
        let settled = settle_reply(&refused, ReplyStatus::Done, 500, None);
        assert_eq!(settled.blocks.len(), 1);
        assert!(matches!(settled.blocks[0], ReplyBlock::ServerToolUse(_)));

        let mut base = AssistantMessage {
            prefix: true,
            status: ReplyStatus::Stopped,
            blocks: vec![ReplyBlock::Text {
                text: "ok".into(),
                citations: Vec::new(),
                is_template: false,
            }],
            ..Default::default()
        };
        assert!(can_continue_reply(&base));
        base.status = ReplyStatus::Done;
        base.stop_reason = Some(StopReason::MaxTokens);
        assert!(can_continue_reply(&base));
        base.stop_reason = Some(StopReason::Refusal);
        assert!(!can_continue_reply(&base));
        base.stop_reason = Some(StopReason::ToolUse);
        assert!(!can_continue_reply(&base));
        base.stop_reason = Some(StopReason::EndTurn);
        assert!(!can_continue_reply(&base));
        base.prefix = false;
        base.stop_reason = None;
        base.status = ReplyStatus::Stopped;
        assert!(!can_continue_reply(&base));
        base.prefix = true;
        base.status = ReplyStatus::Error;
        assert!(!can_continue_reply(&base));
        base.status = ReplyStatus::Stopped;
        base.blocks
            .push(ReplyBlock::ServerToolUse(ServerToolUseBlock {
                id: "t".into(),
                name: "deepseek_web_search".into(),
                input: ServerToolInput::Search {
                    query: None,
                    queries: Vec::new(),
                },
                kind: ServerToolKind::Search,
            }));
        assert!(!can_continue_reply(&base));
        base.blocks = vec![ReplyBlock::Text {
            text: "ok".into(),
            citations: Vec::new(),
            is_template: true,
        }];
        assert!(!can_continue_reply(&base));

        let text = get_reply_text(&AssistantMessage {
            blocks: vec![
                ReplyBlock::Text {
                    text: "a".into(),
                    citations: Vec::new(),
                    is_template: false,
                },
                ReplyBlock::Thinking {
                    thinking: "t".into(),
                    signature: None,
                    started_at: None,
                    ended_at: None,
                    elapsed_seconds: None,
                },
                ReplyBlock::Text {
                    text: "b".into(),
                    citations: Vec::new(),
                    is_template: true,
                },
            ],
            ..Default::default()
        });
        assert_eq!(text, "ab");
    }

    #[test]
    fn merges_consecutive_text_blocks_in_assistant_request_param() {
        let reply = AssistantMessage {
            id: "a1".into(),
            status: ReplyStatus::Done,
            blocks: vec![
                ReplyBlock::Text {
                    text: "first ".into(),
                    citations: Vec::new(),
                    is_template: false,
                },
                ReplyBlock::Text {
                    text: "second".into(),
                    citations: Vec::new(),
                    is_template: false,
                },
            ],
            ..Default::default()
        };
        let param = to_assistant_param(&reply, false, false).expect("assistant param");
        assert_eq!(
            param["content"],
            json!([{ "type": "text", "text": "first second" }])
        );
    }
}
