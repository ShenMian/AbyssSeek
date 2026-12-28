use nsh_core::platform::Locale;
use serde_json::{Value, json};

use crate::domain::branches::get_visible_messages;
use crate::domain::types::{DEFAULT_MODEL, Message, ReplyBlock, Session};

const MAX_TRANSCRIPT_CHARS: usize = 1500;
const MAX_USER_MESSAGE_CHARS: usize = 250;
const MAX_ASSISTANT_MESSAGE_CHARS: usize = 150;
const MAX_TITLE_CHARS: usize = 60;

/// Builds a compact plain-text transcript of the visible branch for title generation.
/// Fenced code blocks are collapsed to `[code]` placeholders and each message is
/// truncated to its opening prefix; if the combined transcript still exceeds the
/// character budget, earlier messages are dropped first.
pub fn build_title_transcript(session: &Session) -> Option<String> {
    let messages = get_visible_messages(session);
    let mut lines = Vec::new();
    for message in messages {
        match message {
            Message::User(user) => {
                let text = user.content.trim();
                let body = if !text.is_empty() {
                    compact_code_blocks(text)
                } else if !user.files.is_empty() {
                    user.files
                        .iter()
                        .map(|file| file.name.trim())
                        .filter(|name| !name.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    String::new()
                };
                if !body.is_empty() {
                    lines.push(format!(
                        "User: {}",
                        truncate_head(&body, MAX_USER_MESSAGE_CHARS)
                    ));
                }
            }
            Message::Assistant(reply) => {
                let body = reply
                    .blocks
                    .iter()
                    .filter_map(|block| match block {
                        ReplyBlock::Text {
                            text,
                            is_template: false,
                            ..
                        } => {
                            let trimmed = text.trim();
                            (!trimmed.is_empty()).then_some(trimmed)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let body = compact_code_blocks(&body);
                if !body.is_empty() {
                    lines.push(format!(
                        "Assistant: {}",
                        truncate_head(&body, MAX_ASSISTANT_MESSAGE_CHARS)
                    ));
                }
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    Some(keep_recent_lines(lines, MAX_TRANSCRIPT_CHARS))
}

fn parse_fence_open(line: &str) -> Option<(char, usize, String)> {
    let trimmed = line.trim_start();
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let rest = trimmed[count * first.len_utf8()..].trim();
    let lang = rest
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned();
    Some((first, count, lang))
}

fn is_fence_close(line: &str, fence_char: char, min_len: usize) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    if count < min_len {
        return false;
    }
    trimmed[count * fence_char.len_utf8()..].trim().is_empty()
}

fn compact_code_blocks(text: &str) -> String {
    let mut out = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    for line in text.lines() {
        if let Some((fence_char, min_len)) = active_fence {
            if is_fence_close(line, fence_char, min_len) {
                active_fence = None;
            }
            continue;
        }
        if let Some((fence_char, count, lang)) = parse_fence_open(line) {
            active_fence = Some((fence_char, count));
            if lang.is_empty() {
                out.push("[code]".to_owned());
            } else {
                out.push(format!("[code: {lang}]"));
            }
            continue;
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_owned());
        }
    }
    out.join("\n")
}

fn truncate_head(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let prefix: String = text.chars().take(max_chars).collect();
    format!("{}...", prefix.trim_end())
}

fn keep_recent_lines(lines: Vec<String>, max_chars: usize) -> String {
    let sep_len = 2; // "\n\n"
    let mut kept = Vec::new();
    let mut used = 0;
    for line in lines.into_iter().rev() {
        let line_len = line.chars().count();
        let added = if kept.is_empty() {
            line_len
        } else {
            line_len + sep_len
        };
        if !kept.is_empty() && used + added > max_chars {
            break;
        }
        used += added;
        kept.push(line);
    }
    kept.reverse();
    kept.join("\n\n")
}

/// Builds the lightweight Messages API payload used to generate a session title.
pub fn build_title_request_body(locale: Locale, transcript: &str) -> Value {
    let is_zh = locale.as_str().starts_with("zh");
    let system = if is_zh {
        "请根据对话内容生成一个简短、准确的标题。要求：使用与对话主要语言一致的语言（若无法判断则使用简体中文），尽量控制在 10 个字以内或简洁短语，不要包含引号、书名号、前缀或任何解释，只返回标题本身。"
    } else {
        "Generate a concise, accurate title for the conversation. Use the conversation's primary language (default to English if unclear). Keep it short (under 6 words if possible). Return only the title itself with no quotes, prefix, markdown formatting, or explanation."
    };
    let user_prompt = if is_zh {
        format!("对话内容：\n{transcript}")
    } else {
        format!("Conversation:\n{transcript}")
    };
    json!({
        "model": DEFAULT_MODEL.as_str(),
        "system": system,
        "messages": [
            {
                "role": "user",
                "content": user_prompt
            }
        ],
        "thinking": { "type": "disabled" },
        "safety_check": { "level": "high" },
        "tools": [],
    })
}

/// Cleans a generated title by taking its first non-empty line and stripping
/// surrounding quotes, markdown heading markers, and excessive length.
pub fn sanitize_generated_title(raw: &str) -> Option<String> {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut cleaned = line.trim_start_matches('#').trim();
    cleaned = strip_matching_wrappers(cleaned);
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return None;
    }
    let truncated: String = cleaned.chars().take(MAX_TITLE_CHARS).collect();
    let final_title = truncated.trim().to_owned();
    (!final_title.is_empty()).then_some(final_title)
}

fn strip_matching_wrappers(mut text: &str) -> &str {
    const WRAPPERS: &[(char, char)] = &[
        ('"', '"'),
        ('\'', '\''),
        ('`', '`'),
        ('“', '”'),
        ('‘', '’'),
        ('「', '」'),
        ('『', '』'),
        ('《', '》'),
    ];
    loop {
        let trimmed = text.trim();
        let mut stripped = false;
        for &(open, close) in WRAPPERS {
            if let Some(rest) = trimmed
                .strip_prefix(open)
                .and_then(|rest| rest.strip_suffix(close))
            {
                text = rest;
                stripped = true;
                break;
            }
        }
        if !stripped {
            return trimmed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{
        AssistantMessage, ReplyStatus, ServerToolInput, ServerToolKind, ServerToolUseBlock,
        UserMessage,
    };

    fn user_msg(id: &str, content: &str) -> Message {
        Message::User(UserMessage {
            id: id.to_owned(),
            created_at: 1,
            content: content.to_owned(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: None,
        })
    }

    fn assistant_msg(id: &str, blocks: Vec<ReplyBlock>) -> Message {
        Message::Assistant(AssistantMessage {
            id: id.to_owned(),
            created_at: 2,
            model: Some(DEFAULT_MODEL),
            thinking: Some(false),
            search: Some(false),
            latest_reminder: None,
            prefix: true,
            status: ReplyStatus::Done,
            blocks,
            stop_reason: None,
            stop_details: None,
            usage: None,
            error: None,
            parent_id: None,
            selected_child_id: None,
        })
    }

    #[test]
    fn builds_transcript_ignoring_thinking_tools_and_templates() {
        let mut session = Session::new("s1".to_owned(), 1);
        session.messages = vec![
            user_msg("u1", "How do I sort a Vec in Rust?"),
            assistant_msg(
                "a1",
                vec![
                    ReplyBlock::Thinking {
                        thinking: "internal reasoning".to_owned(),
                        signature: None,
                        started_at: None,
                        ended_at: None,
                        elapsed_seconds: None,
                    },
                    ReplyBlock::ServerToolUse(ServerToolUseBlock {
                        id: "t1".to_owned(),
                        name: "search".to_owned(),
                        input: ServerToolInput::Search {
                            query: Some("rust sort".to_owned()),
                            queries: Vec::new(),
                        },
                        kind: ServerToolKind::Search,
                    }),
                    ReplyBlock::Text {
                        text: "Use `vec.sort()`.".to_owned(),
                        citations: Vec::new(),
                        is_template: false,
                    },
                    ReplyBlock::Text {
                        text: "template fallback".to_owned(),
                        citations: Vec::new(),
                        is_template: true,
                    },
                ],
            ),
        ];
        session.root_message_id = Some("u1".to_owned());
        if let Message::User(u) = &mut session.messages[0] {
            u.selected_child_id = Some("a1".to_owned());
        }
        if let Message::Assistant(a) = &mut session.messages[1] {
            a.parent_id = Some("u1".to_owned());
        }

        let transcript = build_title_transcript(&session).expect("transcript");
        assert!(transcript.contains("User: How do I sort a Vec in Rust?"));
        assert!(transcript.contains("Assistant: Use `vec.sort()`."));
        assert!(!transcript.contains("internal reasoning"));
        assert!(!transcript.contains("template fallback"));
    }

    #[test]
    fn returns_none_for_empty_session() {
        let session = Session::new("empty".to_owned(), 1);
        assert!(build_title_transcript(&session).is_none());
    }

    #[test]
    fn falls_back_to_attachment_names_for_textless_user_message() {
        let mut session = Session::new("s-file".to_owned(), 1);
        session.root_message_id = Some("u1".to_owned());
        session.messages.push(Message::User(UserMessage {
            id: "u1".to_owned(),
            created_at: 1,
            content: "   ".to_owned(),
            files: vec![crate::domain::types::FileAttachment {
                id: "f1".to_owned(),
                server_id: None,
                image_size_checked: false,
                name: "report.pdf".to_owned(),
                size: 128,
                is_image: false,
                mime_type: "application/pdf".to_owned(),
            }],
            parent_id: None,
            selected_child_id: None,
        }));

        let transcript = build_title_transcript(&session).expect("transcript");
        assert_eq!(transcript, "User: report.pdf");
    }

    #[test]
    fn truncates_each_message_to_its_opening_prefix() {
        let mut session = Session::new("s-long-msg".to_owned(), 1);
        let long_user = format!("{}USER_TAIL", "U".repeat(MAX_USER_MESSAGE_CHARS + 50));
        let long_assistant =
            format!("{}ASSISTANT_TAIL", "A".repeat(MAX_ASSISTANT_MESSAGE_CHARS + 50));
        session.messages = vec![
            user_msg("u1", &long_user),
            assistant_msg(
                "a1",
                vec![ReplyBlock::Text {
                    text: long_assistant,
                    citations: Vec::new(),
                    is_template: false,
                }],
            ),
        ];
        session.root_message_id = Some("u1".to_owned());
        if let Message::User(u) = &mut session.messages[0] {
            u.selected_child_id = Some("a1".to_owned());
        }
        if let Message::Assistant(a) = &mut session.messages[1] {
            a.parent_id = Some("u1".to_owned());
        }

        let transcript = build_title_transcript(&session).expect("transcript");
        assert!(transcript.contains(&format!("User: {}...", "U".repeat(MAX_USER_MESSAGE_CHARS))));
        assert!(transcript.contains(&format!(
            "Assistant: {}...",
            "A".repeat(MAX_ASSISTANT_MESSAGE_CHARS)
        )));
        assert!(!transcript.contains("USER_TAIL"));
        assert!(!transcript.contains("ASSISTANT_TAIL"));
    }

    #[test]
    fn compacts_fenced_code_blocks_before_truncation() {
        let mut session = Session::new("s-code".to_owned(), 1);
        let code = format!(
            "```rust\n{}\n```\nWhy does this borrow fail?\n\n~~~\nplain snippet\n~~~",
            "let x = 1;\n".repeat(40)
        );
        session.root_message_id = Some("u1".to_owned());
        session.messages.push(user_msg("u1", &code));

        let transcript = build_title_transcript(&session).expect("transcript");
        assert!(transcript.contains("[code: rust]"));
        assert!(transcript.contains("Why does this borrow fail?"));
        assert!(transcript.contains("[code]"));
        assert!(!transcript.contains("let x = 1;"));
        assert!(!transcript.contains("plain snippet"));
    }

    #[test]
    fn drops_earlier_messages_when_over_budget() {
        let lines = (0..10)
            .map(|i| format!("User: msg-{i}-{}", "X".repeat(220)))
            .collect::<Vec<_>>();
        let kept = keep_recent_lines(lines, MAX_TRANSCRIPT_CHARS);
        assert!(kept.chars().count() <= MAX_TRANSCRIPT_CHARS);
        assert!(!kept.contains("msg-0-"));
        assert!(!kept.contains("msg-1-"));
        assert!(kept.contains("msg-9-"));
        // Preserves chronological order among retained messages.
        let pos_8 = kept.find("msg-8-").expect("msg-8");
        let pos_9 = kept.find("msg-9-").expect("msg-9");
        assert!(pos_8 < pos_9);
    }

    #[test]
    fn builds_lightweight_title_request_body() {
        let body = build_title_request_body(Locale::EN_US, "User: hi");
        assert_eq!(body["model"], "deepseek-flash");
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
        assert_eq!(body["tools"], json!([]));
        assert_eq!(body["messages"][0]["role"], "user");
        assert!(body["messages"][0]["content"].as_str().unwrap().contains("User: hi"));
    }

    #[test]
    fn sanitizes_generated_titles() {
        assert_eq!(
            sanitize_generated_title("\n  # \"Rust Sorting Guide\" \nmore text"),
            Some("Rust Sorting Guide".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("「Rust 排序指南」"),
            Some("Rust 排序指南".to_owned())
        );
        assert_eq!(sanitize_generated_title("  \"  \"  "), None);
        let long = "x".repeat(80);
        assert_eq!(
            sanitize_generated_title(&long).map(|s| s.chars().count()),
            Some(MAX_TITLE_CHARS)
        );
    }
}
