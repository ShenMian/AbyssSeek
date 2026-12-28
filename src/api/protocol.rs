use serde_json::Value;

use crate::domain::types::{
    ContentBlockDelta, MessageStreamEvent, MessageUsage, OutputBlockStart, ServerToolInput,
    ServerToolKind, ServerToolUseBlock, StopReason, TextCitation, WebFetchContent,
    WebFetchToolResultBlock, WebSearchItem, WebSearchToolResultBlock,
};

fn record(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()
}

fn string_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn optional_string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn nullable_string(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        _ => None,
    }
}

fn json_index(value: &Value) -> Option<u32> {
    let number = value.as_u64()?;
    u32::try_from(number).ok()
}

pub fn error_message(value: &Value) -> Option<String> {
    let error = value.get("error")?.as_object()?;
    error.get("message").and_then(Value::as_str).map(str::to_owned)
}

pub fn read_usage(value: &Value) -> Option<MessageUsage> {
    let object = record(value)?;
    let number = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .map(|n| n.max(0.0).round() as u64)
    };
    Some(MessageUsage {
        input_tokens: number("input_tokens")?,
        cache_creation_input_tokens: number("cache_creation_input_tokens")?,
        cache_read_input_tokens: number("cache_read_input_tokens")?,
        output_tokens: number("output_tokens")?,
    })
}

fn read_citation(value: &Value) -> Option<TextCitation> {
    let _object = record(value)?;
    if string_field(value, "type")? != "web_search_result_location" {
        return None;
    }
    let url = string_field(value, "url")?.to_owned();
    let title = nullable_string(value, "title")?;
    Some(TextCitation {
        url,
        title,
        cited_text: optional_string(value, "cited_text").unwrap_or_default(),
        encrypted_index: optional_string(value, "encrypted_index").unwrap_or_default(),
    })
}

fn read_block(value: &Value) -> Option<OutputBlockStart> {
    let _ = record(value)?;
    match string_field(value, "type")? {
        "text" => {
            let text = string_field(value, "text")?.to_owned();
            let citations = match value.get("citations") {
                None => Vec::new(),
                Some(Value::Array(items)) => items.iter().filter_map(read_citation).collect(),
                Some(_) => Vec::new(),
            };
            Some(OutputBlockStart::Text { text, citations })
        }
        "thinking" => {
            let thinking = string_field(value, "thinking")?.to_owned();
            let signature = optional_string(value, "signature");
            Some(OutputBlockStart::Thinking {
                thinking,
                signature,
            })
        }
        "server_tool_use" => {
            let id = string_field(value, "id")?.to_owned();
            let kind = ServerToolKind::parse(string_field(value, "kind")?)?;
            let name = string_field(value, "name")?.to_owned();
            if !matches!(name.as_str(), "deepseek_web_search" | "deepseek_read_url") {
                return None;
            }
            let input = value.get("input")?.as_object()?;
            let action = input.get("action")?.as_str()?;
            let input = match action {
                "search" => {
                    let queries = input
                        .get("queries")?
                        .as_array()?
                        .iter()
                        .map(|v| v.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()?;
                    let query = input
                        .get("query")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    ServerToolInput::Search { query, queries }
                }
                "open_page" => ServerToolInput::OpenPage {
                    url: input.get("url")?.as_str()?.to_owned(),
                },
                "read_link" => ServerToolInput::ReadLink {
                    url: input.get("url")?.as_str()?.to_owned(),
                },
                "find_in_page" => ServerToolInput::FindInPage {
                    url: input.get("url")?.as_str()?.to_owned(),
                    pattern: input.get("pattern")?.as_str()?.to_owned(),
                },
                _ => return None,
            };
            Some(OutputBlockStart::ServerToolUse(ServerToolUseBlock {
                id,
                name,
                input,
                kind,
            }))
        }
        "web_search_tool_result" => {
            let tool_use_id = string_field(value, "tool_use_id")?.to_owned();
            let kind = ServerToolKind::parse(string_field(value, "kind")?)?;
            if !matches!(
                kind,
                ServerToolKind::Search
                    | ServerToolKind::DeepSearch
                    | ServerToolKind::ImageSearch
                    | ServerToolKind::DeepImageSearch
            ) {
                return None;
            }
            let mut content = Vec::new();
            for item in value.get("content")?.as_array()? {
                let Some(item_obj) = record(item) else {
                    continue;
                };
                match item_obj.get("type").and_then(Value::as_str) {
                    Some("web_search_tool_result_error") => {
                        if let Some(error_code) = item_obj.get("error_code").and_then(Value::as_str)
                        {
                            content.push(WebSearchItem::Error {
                                error_code: error_code.to_owned(),
                            });
                        }
                    }
                    Some("web_search_result") => {
                        let Some(url) = item_obj.get("url").and_then(Value::as_str) else {
                            continue;
                        };
                        let Some(title) = item_obj.get("title").and_then(Value::as_str) else {
                            continue;
                        };
                        let Some(snippet) = nullable_string(item, "snippet") else {
                            continue;
                        };
                        let Some(site_name) = nullable_string(item, "site_name") else {
                            continue;
                        };
                        let Some(site_icon) = nullable_string(item, "site_icon") else {
                            continue;
                        };
                        let Some(page_age) = nullable_string(item, "page_age") else {
                            continue;
                        };
                        content.push(WebSearchItem::Result {
                            url: url.to_owned(),
                            title: title.to_owned(),
                            image_url: optional_string(item, "image_url"),
                            snippet,
                            site_icon,
                            site_name,
                            encrypted_content: optional_string(item, "encrypted_content")
                                .unwrap_or_default(),
                            page_age,
                        });
                    }
                    _ => {}
                }
            }
            Some(OutputBlockStart::WebSearchToolResult(
                WebSearchToolResultBlock {
                    tool_use_id,
                    content,
                    kind,
                },
            ))
        }
        "web_fetch_tool_result" => {
            let tool_use_id = string_field(value, "tool_use_id")?.to_owned();
            let kind = ServerToolKind::parse(string_field(value, "kind")?)?;
            if !matches!(kind, ServerToolKind::ReadLink | ServerToolKind::DeepSearch) {
                return None;
            }
            let payload = value.get("content")?;
            let _ = record(payload)?;
            let content = match string_field(payload, "type")? {
                "web_fetch_tool_result_error" => WebFetchContent::Error {
                    error_code: string_field(payload, "error_code")?.to_owned(),
                },
                "web_fetch_result" => {
                    let url = string_field(payload, "url")?.to_owned();
                    let document = payload.get("content")?;
                    let _ = record(document)?;
                    let published_at = nullable_string(payload, "published_at")?;
                    let title = nullable_string(document, "title")?;
                    let data = document
                        .get("source")
                        .and_then(|source| source.get("data"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    WebFetchContent::Result {
                        url,
                        title,
                        published_at,
                        data,
                    }
                }
                _ => return None,
            };
            Some(OutputBlockStart::WebFetchToolResult(
                WebFetchToolResultBlock {
                    tool_use_id,
                    content,
                    kind,
                    signature: optional_string(value, "signature"),
                },
            ))
        }
        "tool_use" => Some(OutputBlockStart::ToolUse),
        _ => None,
    }
}

fn read_delta(value: &Value) -> Option<ContentBlockDelta> {
    let _ = record(value)?;
    match string_field(value, "type")? {
        "text_delta" => Some(ContentBlockDelta::TextDelta(
            string_field(value, "text")?.to_owned(),
        )),
        "thinking_delta" => Some(ContentBlockDelta::ThinkingDelta(
            string_field(value, "thinking")?.to_owned(),
        )),
        "signature_delta" => Some(ContentBlockDelta::SignatureDelta(
            string_field(value, "signature")?.to_owned(),
        )),
        "citations_delta" => Some(ContentBlockDelta::CitationsDelta(read_citation(
            value.get("citation")?,
        )?)),
        _ => None,
    }
}

/// Validates one decoded SSE JSON payload; unrecognized events are dropped.
pub fn read_message_event(value: &Value) -> Option<MessageStreamEvent> {
    let _ = record(value)?;
    match string_field(value, "type")? {
        "message_start" => {
            let message = value.get("message")?;
            let _ = record(message)?;
            Some(MessageStreamEvent::MessageStart {
                message_id: optional_string(message, "id").unwrap_or_default(),
                model: optional_string(message, "model").unwrap_or_default(),
                usage: message.get("usage").and_then(read_usage),
            })
        }
        "content_block_start" => Some(MessageStreamEvent::ContentBlockStart {
            index: json_index(value.get("index")?)?,
            block: read_block(value.get("content_block")?)?,
        }),
        "content_block_delta" => Some(MessageStreamEvent::ContentBlockDelta {
            index: json_index(value.get("index")?)?,
            delta: read_delta(value.get("delta")?)?,
        }),
        "content_block_stop" => Some(MessageStreamEvent::ContentBlockStop {
            index: json_index(value.get("index")?)?,
        }),
        "message_delta" => {
            let delta = value.get("delta")?;
            let _ = record(delta)?;
            let stop_reason = StopReason::parse(string_field(delta, "stop_reason")?)?;
            Some(MessageStreamEvent::MessageDelta {
                stop_reason,
                stop_details: delta.get("stop_details").cloned().filter(|v| !v.is_null()),
                title: optional_string(delta, "title"),
                usage: value.get("usage").and_then(read_usage),
            })
        }
        "message_stop" => Some(MessageStreamEvent::MessageStop),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_error_messages_and_sanitizes_usage() {
        assert_eq!(
            error_message(&json!({"error": {"message": "bad key"}})),
            Some("bad key".to_owned())
        );
        assert_eq!(error_message(&json!({"error": "bad"})), None);
        assert_eq!(error_message(&json!({})), None);

        let usage = read_usage(&json!({
            "input_tokens": 10.4,
            "cache_creation_input_tokens": -2.0,
            "cache_read_input_tokens": 3.6,
            "output_tokens": 1.4
        }))
        .unwrap();
        assert_eq!(
            usage,
            MessageUsage {
                input_tokens: 10,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 4,
                output_tokens: 1,
            }
        );
        assert!(
            read_usage(&json!({
                "input_tokens": 1,
                "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 0
            }))
            .is_none()
        );
        assert!(
            read_usage(&json!({
                "input_tokens": 1,
                "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 0,
                "output_tokens": "1"
            }))
            .is_none()
        );
        assert!(read_usage(&json!({})).is_none());
    }

    #[test]
    fn parses_message_lifecycle_events() {
        assert_eq!(
            read_message_event(&json!({
                "type": "message_start",
                "message": {
                    "id": "m1",
                    "model": "deepseek-flash",
                    "usage": {
                        "input_tokens": 5,
                        "cache_creation_input_tokens": 0,
                        "cache_read_input_tokens": 0,
                        "output_tokens": 0
                    }
                }
            })),
            Some(MessageStreamEvent::MessageStart {
                message_id: "m1".to_owned(),
                model: "deepseek-flash".to_owned(),
                usage: Some(MessageUsage {
                    input_tokens: 5,
                    ..Default::default()
                }),
            })
        );
        assert_eq!(
            read_message_event(&json!({"type": "message_start", "message": {}})),
            Some(MessageStreamEvent::MessageStart {
                message_id: String::new(),
                model: String::new(),
                usage: None,
            })
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "message_delta",
                "delta": {
                    "stop_reason": "tool_use",
                    "title": "Title",
                    "stop_details": {"reason": "x"}
                },
                "usage": {
                    "input_tokens": 5,
                    "cache_creation_input_tokens": 1,
                    "cache_read_input_tokens": 2,
                    "output_tokens": 3
                }
            })),
            Some(MessageStreamEvent::MessageDelta {
                stop_reason: StopReason::ToolUse,
                stop_details: Some(json!({"reason": "x"})),
                title: Some("Title".to_owned()),
                usage: Some(MessageUsage {
                    input_tokens: 5,
                    cache_creation_input_tokens: 1,
                    cache_read_input_tokens: 2,
                    output_tokens: 3,
                }),
            })
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "message_delta",
                "delta": {"stop_reason": "end_turn", "stop_details": null}
            })),
            Some(MessageStreamEvent::MessageDelta {
                stop_reason: StopReason::EndTurn,
                stop_details: None,
                title: None,
                usage: None,
            })
        );
        assert_eq!(
            read_message_event(&json!({"type": "message_stop"})),
            Some(MessageStreamEvent::MessageStop)
        );
        assert_eq!(
            read_message_event(&json!({"type": "content_block_stop", "index": 2})),
            Some(MessageStreamEvent::ContentBlockStop { index: 2 })
        );
        assert_eq!(read_message_event(&json!({"type": "ping"})), None);
        assert_eq!(
            read_message_event(&json!({"type": "message_delta", "delta": {"stop_reason": "bogus"}})),
            None
        );
        assert_eq!(
            read_message_event(&json!({"type": "message_delta", "delta": {}})),
            None
        );
        assert_eq!(read_message_event(&json!(["not", "an", "object"])), None);
    }

    #[test]
    fn parses_text_and_thinking_block_starts() {
        let event = read_message_event(&json!({
            "type": "content_block_start",
            "index": 2,
            "content_block": {
                "type": "text",
                "text": "hi",
                "citations": [
                    {
                        "type": "web_search_result_location",
                        "url": "https://example.com/a",
                        "title": "Example",
                        "cited_text": "quote",
                        "encrypted_index": "idx"
                    },
                    {"type": "other", "url": "https://ignored.example"},
                    {"type": "web_search_result_location", "url": "https://example.com/b"}
                ]
            }
        }));
        let Some(MessageStreamEvent::ContentBlockStart {
            index,
            block: OutputBlockStart::Text { text, citations },
        }) = event
        else {
            panic!("expected text block start");
        };
        assert_eq!(index, 2);
        assert_eq!(text, "hi");
        assert_eq!(
            citations,
            vec![
                TextCitation {
                    url: "https://example.com/a".to_owned(),
                    title: Some("Example".to_owned()),
                    cited_text: "quote".to_owned(),
                    encrypted_index: "idx".to_owned(),
                },
                TextCitation {
                    url: "https://example.com/b".to_owned(),
                    title: None,
                    cited_text: String::new(),
                    encrypted_index: String::new(),
                },
            ]
        );

        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "thinking", "thinking": "hmm"}
            })),
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::Thinking {
                    thinking: "hmm".to_owned(),
                    signature: None,
                },
            })
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 1,
                "content_block": {
                    "type": "thinking",
                    "thinking": "hmm",
                    "signature": "sig"
                }
            })),
            Some(MessageStreamEvent::ContentBlockStart {
                index: 1,
                block: OutputBlockStart::Thinking {
                    thinking: "hmm".to_owned(),
                    signature: Some("sig".to_owned()),
                },
            })
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": -1,
                "content_block": {"type": "text", "text": "bad"}
            })),
            None
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "text"}
            })),
            None
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "unknown"}
            })),
            None
        );
    }

    #[test]
    fn parses_server_tool_use_inputs() {
        let search = read_message_event(&json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": {
                "type": "server_tool_use",
                "id": "t1",
                "name": "deepseek_web_search",
                "kind": "search",
                "input": {"action": "search", "query": "rust", "queries": ["a", "b"]}
            }
        }));
        assert_eq!(
            search,
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::ServerToolUse(ServerToolUseBlock {
                    id: "t1".to_owned(),
                    name: "deepseek_web_search".to_owned(),
                    input: ServerToolInput::Search {
                        query: Some("rust".to_owned()),
                        queries: vec!["a".to_owned(), "b".to_owned()],
                    },
                    kind: ServerToolKind::Search,
                }),
            })
        );

        for (action, input, expected) in [
            (
                "open_page",
                json!({"action": "open_page", "url": "https://example.com"}),
                ServerToolInput::OpenPage {
                    url: "https://example.com".to_owned(),
                },
            ),
            (
                "read_link",
                json!({"action": "read_link", "url": "https://example.com/r"}),
                ServerToolInput::ReadLink {
                    url: "https://example.com/r".to_owned(),
                },
            ),
            (
                "find_in_page",
                json!({
                    "action": "find_in_page",
                    "url": "https://example.com/f",
                    "pattern": "needle"
                }),
                ServerToolInput::FindInPage {
                    url: "https://example.com/f".to_owned(),
                    pattern: "needle".to_owned(),
                },
            ),
        ] {
            assert_eq!(
                read_message_event(&json!({
                    "type": "content_block_start",
                    "index": 0,
                    "content_block": {
                        "type": "server_tool_use",
                        "id": action,
                        "name": "deepseek_read_url",
                        "kind": "read_link",
                        "input": input
                    }
                })),
                Some(MessageStreamEvent::ContentBlockStart {
                    index: 0,
                    block: OutputBlockStart::ServerToolUse(ServerToolUseBlock {
                        id: action.to_owned(),
                        name: "deepseek_read_url".to_owned(),
                        input: expected,
                        kind: ServerToolKind::ReadLink,
                    }),
                })
            );
        }

        for block in [
            json!({
                "type": "server_tool_use",
                "id": "t",
                "name": "other_tool",
                "kind": "search",
                "input": {"action": "search", "queries": []}
            }),
            json!({
                "type": "server_tool_use",
                "id": "t",
                "name": "deepseek_web_search",
                "kind": "unknown",
                "input": {"action": "search", "queries": []}
            }),
            json!({
                "type": "server_tool_use",
                "id": "t",
                "name": "deepseek_web_search",
                "kind": "search",
                "input": {"action": "search", "queries": ["ok", 1]}
            }),
            json!({
                "type": "server_tool_use",
                "id": "t",
                "name": "deepseek_read_url",
                "kind": "read_link",
                "input": {"action": "unknown"}
            }),
            json!({
                "type": "server_tool_use",
                "id": "t",
                "name": "deepseek_web_search",
                "kind": "search",
                "input": "not an object"
            }),
        ] {
            assert_eq!(
                read_message_event(&json!({
                    "type": "content_block_start",
                    "index": 0,
                    "content_block": block
                })),
                None
            );
        }
    }

    #[test]
    fn parses_web_search_tool_results() {
        let event = read_message_event(&json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": {
                "type": "web_search_tool_result",
                "tool_use_id": "s1",
                "kind": "deep_search",
                "content": [
                    {
                        "type": "web_search_result",
                        "url": "https://a.example",
                        "title": "A",
                        "image_url": "https://img.example/a.png",
                        "snippet": "snip",
                        "site_name": "Site",
                        "site_icon": null,
                        "page_age": null,
                        "encrypted_content": "enc"
                    },
                    {"type": "web_search_tool_result_error", "error_code": "rate_limit"},
                    {"type": "web_search_result", "url": "https://missing-title.example"},
                    {"type": "unknown"},
                    "not an object"
                ]
            }
        }));
        assert_eq!(
            event,
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::WebSearchToolResult(WebSearchToolResultBlock {
                    tool_use_id: "s1".to_owned(),
                    kind: ServerToolKind::DeepSearch,
                    content: vec![
                        WebSearchItem::Result {
                            url: "https://a.example".to_owned(),
                            title: "A".to_owned(),
                            image_url: Some("https://img.example/a.png".to_owned()),
                            snippet: Some("snip".to_owned()),
                            site_icon: None,
                            site_name: Some("Site".to_owned()),
                            encrypted_content: "enc".to_owned(),
                            page_age: None,
                        },
                        WebSearchItem::Error {
                            error_code: "rate_limit".to_owned(),
                        },
                    ],
                }),
            })
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {
                    "type": "web_search_tool_result",
                    "tool_use_id": "s1",
                    "kind": "read_link",
                    "content": []
                }
            })),
            None
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {
                    "type": "web_search_tool_result",
                    "tool_use_id": "s1",
                    "kind": "search"
                }
            })),
            None
        );
    }

    #[test]
    fn parses_web_fetch_tool_results() {
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {
                    "type": "web_fetch_tool_result",
                    "tool_use_id": "f1",
                    "kind": "read_link",
                    "signature": "sig",
                    "content": {
                        "type": "web_fetch_result",
                        "url": "https://example.com",
                        "published_at": "2025-01-02",
                        "content": {
                            "title": "Example",
                            "source": {"type": "text", "data": "hello"}
                        }
                    }
                }
            })),
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "f1".to_owned(),
                    kind: ServerToolKind::ReadLink,
                    content: WebFetchContent::Result {
                        url: "https://example.com".to_owned(),
                        title: Some("Example".to_owned()),
                        published_at: Some("2025-01-02".to_owned()),
                        data: "hello".to_owned(),
                    },
                    signature: Some("sig".to_owned()),
                }),
            })
        );
        let error = read_message_event(&json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": {
                "type": "web_fetch_tool_result",
                "tool_use_id": "f2",
                "kind": "deep_search",
                "content": {
                    "type": "web_fetch_tool_result_error",
                    "error_code": "not_found"
                }
            }
        }));
        assert_eq!(
            error,
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "f2".to_owned(),
                    kind: ServerToolKind::DeepSearch,
                    content: WebFetchContent::Error {
                        error_code: "not_found".to_owned(),
                    },
                    signature: None,
                }),
            })
        );
        let result_without_source = read_message_event(&json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": {
                "type": "web_fetch_tool_result",
                "tool_use_id": "f3",
                "kind": "read_link",
                "content": {
                    "type": "web_fetch_result",
                    "url": "https://example.com/3",
                    "content": {"title": null}
                }
            }
        }));
        assert!(matches!(
            result_without_source,
            Some(MessageStreamEvent::ContentBlockStart {
                block: OutputBlockStart::WebFetchToolResult(WebFetchToolResultBlock {
                    content: WebFetchContent::Result { title: None, data, .. },
                    ..
                }),
                ..
            }) if data.is_empty()
        ));
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {
                    "type": "web_fetch_tool_result",
                    "tool_use_id": "f4",
                    "kind": "search",
                    "content": {"type": "web_fetch_result", "url": "https://x", "content": {}}
                }
            })),
            None
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "tool_use", "id": "tool", "name": "x"}
            })),
            Some(MessageStreamEvent::ContentBlockStart {
                index: 0,
                block: OutputBlockStart::ToolUse,
            })
        );
    }

    #[test]
    fn parses_content_block_deltas_and_rejects_malformed() {
        let cases = [
            (
                json!({"type": "text_delta", "text": "hi"}),
                ContentBlockDelta::TextDelta("hi".to_owned()),
            ),
            (
                json!({"type": "thinking_delta", "thinking": "hmm"}),
                ContentBlockDelta::ThinkingDelta("hmm".to_owned()),
            ),
            (
                json!({"type": "signature_delta", "signature": "sig"}),
                ContentBlockDelta::SignatureDelta("sig".to_owned()),
            ),
            (
                json!({
                    "type": "citations_delta",
                    "citation": {
                        "type": "web_search_result_location",
                        "url": "https://example.com",
                        "title": null,
                        "cited_text": "quote"
                    }
                }),
                ContentBlockDelta::CitationsDelta(TextCitation {
                    url: "https://example.com".to_owned(),
                    title: None,
                    cited_text: "quote".to_owned(),
                    encrypted_index: String::new(),
                }),
            ),
        ];
        for (delta, expected) in cases {
            assert_eq!(
                read_message_event(&json!({
                    "type": "content_block_delta",
                    "index": 3,
                    "delta": delta
                })),
                Some(MessageStreamEvent::ContentBlockDelta {
                    index: 3,
                    delta: expected,
                })
            );
        }
        for delta in [
            json!({"type": "citations_delta", "citation": {"type": "other"}}),
            json!({"type": "unknown"}),
            json!({"type": "text_delta"}),
            json!("not an object"),
        ] {
            assert_eq!(
                read_message_event(&json!({
                    "type": "content_block_delta",
                    "index": 0,
                    "delta": delta
                })),
                None
            );
        }
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_delta",
                "index": 4_294_967_296u64,
                "delta": {"type": "text_delta", "text": "x"}
            })),
            None
        );
        assert_eq!(
            read_message_event(&json!({
                "type": "content_block_delta",
                "delta": {"type": "text_delta", "text": "x"}
            })),
            None
        );
    }
}
