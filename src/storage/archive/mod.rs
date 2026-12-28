use unicode_normalization::UnicodeNormalization;

use crate::domain::types::Session;
use crate::storage::db::ImageFile;

mod export;
mod import;
mod zip_io;

pub use export::write_archive;
pub use import::{check_archive_format, parse_archive};

pub const EXPORT_FORMAT_VERSION: u64 = 3;
pub const MANIFEST_PATH: &str = "manifest.json";
pub const USER_PATH: &str = "user.json";
pub const INDEX_PATH: &str = "chat_session_index.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupError {
    InvalidJson,
    Unrecognized,
    NewerVersion,
    InvalidVersion,
    Incomplete,
    InvalidBranches,
    InvalidFiles,
    Io(String),
}


#[derive(Clone, Debug)]
pub struct ParsedArchive {
    pub sessions: Vec<Session>,
    pub images: Vec<ImageFile>,
}

pub fn session_path(session_id: &str) -> String {
    format!("chat_sessions/{session_id}.json")
}

pub fn session_files_dir(session_id: &str) -> String {
    format!("chat_sessions/{session_id}_files/")
}

pub fn parse_session_path(path: &str) -> Option<&str> {
    path.strip_prefix("chat_sessions/")?
        .strip_suffix(".json")
        .filter(|id| !id.is_empty() && !id.contains('/'))
}

pub(super) fn file_owner(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("chat_sessions/")?;
    let (owner, _) = rest.split_once("_files/")?;
    (!owner.is_empty()).then_some(owner)
}

fn safe_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    if replaced.is_empty() || replaced == "." || replaced == ".." {
        "unnamed".to_owned()
    } else {
        replaced
    }
}

pub fn image_path(session_id: &str, file_id: &str, file_name: &str) -> String {
    format!(
        "{}{}_{}",
        session_files_dir(session_id),
        safe_name(file_id),
        safe_name(file_name)
    )
    .nfc()
    .collect()
}

pub fn format_backup_file_name(date: &str) -> String {
    format!("deepseek_data-{date}.zip")
}


#[cfg(test)]
mod tests {
    use super::*;
    use super::export::{
        archive_reply_status, assistant_fragments, context_tokens, iso_or_null, strip_citations,
    };
    use super::import::{check_manifest, detect_image_type};
    use super::zip_io::validate_entry_path;
    use nsh_core::platform::Locale;
    use serde_json::{Value, json};
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    use crate::domain::types::{
        FileAttachment, Message, ReplyBlock, ReplyStatus, ServerToolInput, ServerToolKind,
        ServerToolUseBlock, StopReason, WebFetchContent, WebFetchToolResultBlock,
        WebSearchItem, WebSearchToolResultBlock,
    };
    use crate::domain::branches::get_visible_messages;
    use crate::domain::reply::get_reply_text;
    use crate::domain::types::{AssistantMessage, ChatModel, UserMessage};

    fn sample_session() -> Session {
        let mut session = Session::new("session-1", 1_700_000_000_000);
        session.title = "测试会话".into();
        session.updated_at = 1_700_000_100_000;
        session.messages.push(Message::User(UserMessage {
            id: "u1".into(),
            created_at: 1_700_000_000_100,
            content: "你好".into(),
            files: vec![FileAttachment {
                id: "img1".into(),
                server_id: None,
                image_size_checked: false,
                name: "图片.png".into(),
                size: 8,
                is_image: true,
                mime_type: "image/png".into(),
            }],
            parent_id: None,
            selected_child_id: Some("a1".into()),
        }));
        session.messages.push(Message::Assistant(AssistantMessage {
            id: "a1".into(),
            created_at: 1_700_000_000_200,
            model: Some(ChatModel::DeepseekFlash),
            thinking: Some(true),
            search: Some(false),
            prefix: true,
            status: ReplyStatus::Done,
            blocks: vec![
                ReplyBlock::Thinking {
                    thinking: "想一想".into(),
                    signature: None,
                    started_at: Some(0),
                    ended_at: Some(2000),
                    elapsed_seconds: None,
                },
                ReplyBlock::Text {
                    text: "你好！".into(),
                    citations: Vec::new(),
                    is_template: false,
                },
            ],
            stop_reason: Some(StopReason::EndTurn),
            parent_id: Some("u1".into()),
            ..Default::default()
        }));
        session.root_message_id = Some("u1".into());
        session
    }

    #[test]
    fn round_trips_session_and_image() {
        let mut session = sample_session();
        session.pinned = true;
        let png = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
        let bytes = write_archive(&[session.clone()], crate::domain::settings::zh_cn(), |id| {
            (id == "img1").then(|| png.clone())
        })
        .unwrap();
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
        check_archive_format(&bytes).unwrap();
        let parsed = parse_archive(&bytes).unwrap();
        assert_eq!(parsed.sessions.len(), 1);
        let restored = &parsed.sessions[0];
        assert_eq!(restored.title, "测试会话");
        assert!(restored.pinned);
        assert_eq!(restored.messages.len(), 2);
        let visible = get_visible_messages(restored);
        assert_eq!(visible.len(), 2);
        let user = visible[0].as_user().unwrap();
        assert_eq!(user.files[0].mime_type, "image/png");
        let assistant = visible[1].as_assistant().unwrap();
        assert_eq!(get_reply_text(assistant), "你好！");
        assert_eq!(parsed.images.len(), 1);
        assert_eq!(parsed.images[0].bytes, png);
    }

    #[test]
    fn rejects_wrong_version_and_missing_index() {
        let manifest_bad = {
            let cursor = Cursor::new(Vec::new());
            let mut zip = ZipWriter::new(cursor);
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file(MANIFEST_PATH, options).unwrap();
            zip.write_all(br#"{"export_format_version":4}"#).unwrap();
            zip.finish().unwrap().into_inner()
        };
        assert_eq!(check_archive_format(&manifest_bad), Err(BackupError::NewerVersion));
        let archive = write_archive(&[sample_session()], crate::domain::settings::zh_cn(), |_| None).unwrap();
        assert!(parse_archive(&archive).is_ok());
        assert_eq!(
            parse_archive(b"not a zip").err(),
            Some(BackupError::Unrecognized)
        );
    }

    fn zip_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (path, bytes) in entries {
            zip.start_file(
                *path,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn parses_session_paths_and_sanitizes_image_names() {
        assert_eq!(parse_session_path("chat_sessions/abc.json"), Some("abc"));
        assert_eq!(parse_session_path("chat_sessions/.json"), None);
        assert_eq!(parse_session_path("chat_sessions/a/b.json"), None);
        assert_eq!(parse_session_path("chat_sessions/a.json.txt"), None);
        assert_eq!(parse_session_path("other/a.json"), None);
        assert_eq!(parse_session_path("chat_sessions/"), None);

        assert_eq!(file_owner("chat_sessions/s1_files/x.png"), Some("s1"));
        assert_eq!(file_owner("chat_sessions/s1_files/"), Some("s1"));
        assert_eq!(file_owner("chat_sessions/_files/x.png"), None);
        assert_eq!(file_owner("other/s1_files/x.png"), None);

        assert_eq!(
            image_path("s1", "a/b", ".."),
            "chat_sessions/s1_files/a_b_unnamed"
        );
        assert_eq!(
            image_path("s1", "id", "a\\b.png"),
            "chat_sessions/s1_files/id_a_b.png"
        );
        assert_eq!(
            image_path("s1", "id", ""),
            "chat_sessions/s1_files/id_unnamed"
        );
        assert_eq!(
            image_path("s1", "id", "e\u{301}.png"),
            "chat_sessions/s1_files/id_\u{e9}.png"
        );
        assert_eq!(format_backup_file_name("2025-01-02"), "deepseek_data-2025-01-02.zip");
    }

    #[test]
    fn strips_valid_citations_and_keeps_malformed_markers() {
        assert_eq!(strip_citations("a[citation:1]b[citation:22]c"), "abc");
        assert_eq!(strip_citations("plain"), "plain");
        assert_eq!(strip_citations("[citation:]"), "[citation:]");
        assert_eq!(strip_citations("[citation:1"), "[citation:1");
        assert_eq!(strip_citations("[citation:x][citation:2]"), "[citation:x]");
    }

    #[test]
    fn detects_supported_image_types() {
        assert_eq!(detect_image_type(&[0xff, 0xd8, 0xff, 0]), "image/jpeg");
        assert_eq!(
            detect_image_type(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            "image/png"
        );
        assert_eq!(detect_image_type(b"GIF87a"), "image/gif");
        assert_eq!(detect_image_type(b"GIF89a"), "image/gif");
        assert_eq!(detect_image_type(b"RIFF\0\0\0\0WEBP"), "image/webp");
        assert_eq!(detect_image_type(b"BM1234"), "image/bmp");
        assert_eq!(detect_image_type(&[0x49, 0x49, 0x2a, 0]), "image/tiff");
        assert_eq!(detect_image_type(&[0x4d, 0x4d, 0, 0x2a]), "image/tiff");
        assert_eq!(detect_image_type(b"\0\0\0\0ftypavif"), "image/avif");
        assert_eq!(detect_image_type(b"\0\0\0\0ftypavis"), "image/avif");
        assert_eq!(detect_image_type(b"RIFF\0\0\0\0WAVE"), "");
        assert_eq!(detect_image_type(b"\0\0\0\0ftypmp4"), "");
        assert_eq!(detect_image_type(b""), "");
    }

    #[test]
    fn validates_archive_entry_paths() {
        assert_eq!(validate_entry_path("manifest.json"), Ok(()));
        assert_eq!(validate_entry_path("chat_sessions/s1_files/x.png"), Ok(()));
        assert_eq!(validate_entry_path("chat_sessions/"), Ok(()));
        for path in [
            "",
            "a\\b",
            "a\0b",
            "C:foo",
            "/a",
            "a//b",
            "./a",
            "a/./b",
            "../a",
            "a/../b",
        ] {
            assert_eq!(
                validate_entry_path(path),
                Err(BackupError::Incomplete),
                "{path:?}"
            );
        }
    }

    #[test]
    fn checks_manifest_versions_and_zip_structure() {
        assert_eq!(
            check_manifest(&json!({"export_format_version": 3})),
            Ok(())
        );
        assert_eq!(
            check_manifest(&json!({"export_format_version": 2})),
            Err(BackupError::InvalidVersion)
        );
        assert_eq!(
            check_manifest(&json!({"export_format_version": "3"})),
            Err(BackupError::InvalidVersion)
        );
        assert_eq!(check_manifest(&json!({})), Err(BackupError::InvalidVersion));
        assert_eq!(
            check_manifest(&json!({"export_format_version": 4})),
            Err(BackupError::NewerVersion)
        );
        assert_eq!(check_manifest(&json!([1])), Err(BackupError::Incomplete));

        let manifest = br#"{"export_format_version":3}"#;
        let valid = zip_entries(&[(MANIFEST_PATH, manifest)]);
        assert_eq!(check_archive_format(&valid), Ok(()));
        assert_eq!(parse_archive(&valid).err(), Some(BackupError::Incomplete));

        let with_bom = zip_entries(&[(
            MANIFEST_PATH,
            b"\xef\xbb\xbf{\"export_format_version\":3}",
        )]);
        assert_eq!(check_archive_format(&with_bom), Ok(()));

        let invalid_json = zip_entries(&[(MANIFEST_PATH, b"{not json")]);
        assert_eq!(
            check_archive_format(&invalid_json),
            Err(BackupError::InvalidJson)
        );

        let manifest_not_first = zip_entries(&[("other.txt", b"x"), (MANIFEST_PATH, manifest)]);
        assert_eq!(
            check_archive_format(&manifest_not_first),
            Err(BackupError::Unrecognized)
        );

        let bad_path = zip_entries(&[(MANIFEST_PATH, manifest), ("../evil", b"x")]);
        assert_eq!(
            check_archive_format(&bad_path),
            Err(BackupError::Incomplete)
        );
    }

    #[test]
    fn round_trips_rich_reply_blocks_and_metadata() {
        use crate::domain::types::MessageUsage;

        let png = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
        let mut session = Session::new("rich", 1_700_000_000_000);
        session.title = "Rich session".into();
        session.updated_at = 1_700_000_500_000;
        session.pinned = true;
        session.messages.push(Message::User(UserMessage {
            id: "u1".into(),
            created_at: 1_700_000_000_100,
            content: "question".into(),
            files: vec![
                FileAttachment {
                    id: "img1".into(),
                    server_id: None,
                    image_size_checked: false,
                    name: "图.png".into(),
                    size: png.len() as u64,
                    is_image: true,
                    mime_type: "image/png".into(),
                },
                FileAttachment {
                    id: "doc1".into(),
                    server_id: None,
                    image_size_checked: false,
                    name: "a.pdf".into(),
                    size: 3,
                    is_image: false,
                    mime_type: "application/pdf".into(),
                },
            ],
            parent_id: None,
            selected_child_id: Some("a1".into()),
        }));
        session.messages.push(Message::Assistant(AssistantMessage {
            id: "a1".into(),
            created_at: 1_700_000_000_200,
            model: Some(ChatModel::DeepseekFlash),
            thinking: Some(true),
            search: Some(true),
            latest_reminder: None,
            prefix: true,
            status: ReplyStatus::Done,
            blocks: vec![
                ReplyBlock::Thinking {
                    thinking: "plan".into(),
                    signature: None,
                    started_at: Some(100),
                    ended_at: Some(2_200),
                    elapsed_seconds: None,
                },
                ReplyBlock::Text {
                    text: "answer [citation:1] end".into(),
                    citations: Vec::new(),
                    is_template: false,
                },
                ReplyBlock::ServerToolUse(ServerToolUseBlock {
                    id: "t1".into(),
                    name: "deepseek_web_search".into(),
                    input: ServerToolInput::Search {
                        query: Some("hello".into()),
                        queries: vec!["hello".into()],
                    },
                    kind: ServerToolKind::Search,
                }),
                ReplyBlock::WebSearchToolResult(WebSearchToolResultBlock {
                    tool_use_id: "t1".into(),
                    kind: ServerToolKind::Search,
                    content: vec![WebSearchItem::Result {
                        url: "https://a.example".into(),
                        title: "A".into(),
                        image_url: None,
                        snippet: Some("snippet".into()),
                        site_icon: None,
                        site_name: Some("Site".into()),
                        encrypted_content: String::new(),
                        page_age: Some("2025-01-02T03:04:05Z".into()),
                    }],
                }),
                ReplyBlock::ServerToolUse(ServerToolUseBlock {
                    id: "t2".into(),
                    name: "deepseek_read_url".into(),
                    input: ServerToolInput::OpenPage {
                        url: String::new(),
                    },
                    kind: ServerToolKind::DeepSearch,
                }),
                ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "t2".into(),
                    kind: ServerToolKind::DeepSearch,
                    content: WebFetchContent::Result {
                        url: "https://deep.example".into(),
                        title: Some("Deep".into()),
                        published_at: Some("2024-01-01T00:00:00Z".into()),
                        data: "text".into(),
                    },
                    signature: None,
                }),
                ReplyBlock::ServerToolUse(ServerToolUseBlock {
                    id: "t3".into(),
                    name: "deepseek_read_url".into(),
                    input: ServerToolInput::FindInPage {
                        url: "https://x.example".into(),
                        pattern: "needle".into(),
                    },
                    kind: ServerToolKind::DeepSearch,
                }),
                ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "t3".into(),
                    kind: ServerToolKind::DeepSearch,
                    content: WebFetchContent::Error {
                        error_code: "x".into(),
                    },
                    signature: None,
                }),
                ReplyBlock::ServerToolUse(ServerToolUseBlock {
                    id: "t4".into(),
                    name: "deepseek_read_url".into(),
                    input: ServerToolInput::ReadLink {
                        url: "https://read.example".into(),
                    },
                    kind: ServerToolKind::ReadLink,
                }),
                ReplyBlock::WebFetchToolResult(WebFetchToolResultBlock {
                    tool_use_id: "t4".into(),
                    kind: ServerToolKind::ReadLink,
                    content: WebFetchContent::Result {
                        url: "https://read.example".into(),
                        title: Some("Read".into()),
                        published_at: None,
                        data: String::new(),
                    },
                    signature: Some("sig".into()),
                }),
            ],
            stop_reason: Some(StopReason::EndTurn),
            stop_details: None,
            usage: Some(MessageUsage {
                input_tokens: 1,
                cache_creation_input_tokens: 2,
                cache_read_input_tokens: 3,
                output_tokens: 4,
            }),
            error: None,
            parent_id: Some("u1".into()),
            selected_child_id: None,
        }));
        session.root_message_id = Some("u1".into());

        let bytes = write_archive(&[session], crate::domain::settings::zh_cn(), |id| {
            (id == "img1").then(|| png.clone())
        })
        .unwrap();
        let parsed = parse_archive(&bytes).unwrap();
        assert_eq!(parsed.sessions.len(), 1);
        assert_eq!(parsed.images.len(), 1);
        assert_eq!(parsed.images[0].bytes, png);
        let restored = &parsed.sessions[0];
        assert_eq!(restored.title, "Rich session");
        assert!(restored.pinned);
        assert_eq!(restored.messages.len(), 2);
        let user = restored.messages[0].as_user().unwrap();
        assert_eq!(user.content, "question");
        assert_eq!(user.files.len(), 2);
        assert_eq!(user.files[0].mime_type, "image/png");
        assert_eq!(user.files[1].name, "a.pdf");

        let reply = restored.messages[1].as_assistant().unwrap();
        assert_eq!(reply.status, ReplyStatus::Done);
        assert_eq!(reply.thinking, Some(true));
        assert_eq!(reply.search, Some(true));
        assert_eq!(reply.blocks.len(), 10);
        match &reply.blocks[0] {
            ReplyBlock::Thinking {
                thinking,
                elapsed_seconds,
                ..
            } => {
                assert_eq!(thinking, "plan");
                assert!((elapsed_seconds.unwrap() - 2.1).abs() < 0.001);
            }
            other => panic!("unexpected block: {other:?}"),
        }
        assert!(matches!(
            &reply.blocks[1],
            ReplyBlock::Text { text, .. } if text == "answer  end"
        ));
        assert!(matches!(
            &reply.blocks[2],
            ReplyBlock::ServerToolUse(block)
                if block.kind == ServerToolKind::DeepSearch
                    && matches!(&block.input, ServerToolInput::Search { queries, .. } if queries == &["hello"])
        ));
        match &reply.blocks[3] {
            ReplyBlock::WebSearchToolResult(result) => match &result.content[0] {
                WebSearchItem::Result {
                    url,
                    title,
                    snippet,
                    site_name,
                    page_age,
                    ..
                } => {
                    assert_eq!(url, "https://a.example");
                    assert_eq!(title, "A");
                    assert_eq!(snippet.as_deref(), Some("snippet"));
                    assert_eq!(site_name.as_deref(), Some("Site"));
                    assert!(page_age.is_some());
                }
                other => panic!("unexpected item: {other:?}"),
            },
            other => panic!("unexpected block: {other:?}"),
        }
        assert!(matches!(
            &reply.blocks[4],
            ReplyBlock::ServerToolUse(block)
                if matches!(&block.input, ServerToolInput::OpenPage { url } if url == "https://deep.example")
        ));
        assert!(matches!(
            &reply.blocks[5],
            ReplyBlock::WebFetchToolResult(block)
                if matches!(
                    &block.content,
                    WebFetchContent::Result { url, title, published_at, .. }
                        if url == "https://deep.example"
                            && title.as_deref() == Some("Deep")
                            && published_at.as_deref() == Some("2024-01-01T00:00:00Z")
                )
        ));
        assert!(matches!(
            &reply.blocks[6],
            ReplyBlock::ServerToolUse(block)
                if matches!(&block.input, ServerToolInput::FindInPage { pattern, .. } if pattern == "needle")
        ));
        assert!(matches!(
            &reply.blocks[7],
            ReplyBlock::WebFetchToolResult(block)
                if matches!(&block.content, WebFetchContent::Error { .. })
        ));
        let signed = reply.blocks.iter().any(|block| {
            matches!(
                block,
                ReplyBlock::WebFetchToolResult(fetch)
                    if fetch.signature.as_deref() == Some("sig")
                        && matches!(
                            &fetch.content,
                            WebFetchContent::Result { url, title, .. }
                                if url == "https://read.example"
                                    && title.as_deref() == Some("Read")
                        )
            )
        });
        assert!(signed);
    }

    #[test]
    fn classifies_statuses_and_converts_fragments() {
        let status = |reply: &AssistantMessage| archive_reply_status(reply);
        let reply = |status: ReplyStatus, stop: Option<StopReason>| AssistantMessage {
            status,
            stop_reason: stop,
            ..Default::default()
        };
        assert_eq!(status(&reply(ReplyStatus::Done, Some(StopReason::EndTurn))), "FINISHED");
        assert_eq!(status(&reply(ReplyStatus::Done, Some(StopReason::MaxTokens))), "INCOMPLETE");
        assert_eq!(status(&reply(ReplyStatus::Stopped, None)), "INCOMPLETE");
        assert_eq!(status(&reply(ReplyStatus::Error, None)), "FAILED");
        assert_eq!(status(&reply(ReplyStatus::Pending, None)), "WIP");
        assert_eq!(status(&reply(ReplyStatus::Streaming, None)), "WIP");
        assert_eq!(status(&reply(ReplyStatus::Done, Some(StopReason::Refusal))), "CONTENT_FILTER");

        let template = |text: &str| ReplyBlock::Text {
            text: text.into(),
            citations: Vec::new(),
            is_template: true,
        };
        let normal = |text: &str| ReplyBlock::Text {
            text: text.into(),
            citations: Vec::new(),
            is_template: false,
        };
        let fragments = assistant_fragments(
            &AssistantMessage {
                blocks: vec![
                    ReplyBlock::Thinking {
                        thinking: String::new(),
                        signature: None,
                        started_at: None,
                        ended_at: None,
                        elapsed_seconds: None,
                    },
                    template("T1"),
                    normal("N1"),
                    normal("N2"),
                    template("T2"),
                    ReplyBlock::Thinking {
                        thinking: "plan".into(),
                        signature: None,
                        started_at: Some(1_000),
                        ended_at: Some(1_500),
                        elapsed_seconds: None,
                    },
                ],
                ..Default::default()
            },
            Locale::EN_US,
        );
        assert_eq!(
            fragments,
            vec![
                json!({"type": "TEMPLATE_RESPONSE", "content": "T1"}),
                json!({"type": "RESPONSE", "content": "N1N2"}),
                json!({"type": "TEMPLATE_RESPONSE", "content": "T2"}),
                json!({"type": "THINK", "content": "plan", "elapsed_secs": 0.5}),
            ]
        );

        let refusal = AssistantMessage {
            stop_reason: Some(StopReason::Refusal),
            ..Default::default()
        };
        let fragments = assistant_fragments(&refusal, Locale::EN_US);
        assert_eq!(fragments.len(), 1);
        assert_eq!(fragments[0]["type"], "TEMPLATE_RESPONSE");
        assert_eq!(
            fragments[0]["content"],
            crate::translate(Locale::EN_US, "reply.refused")
        );

        let error = AssistantMessage {
            status: ReplyStatus::Error,
            error: Some(crate::domain::types::ReplyError {
                kind: crate::domain::types::ApiErrorKind::Http,
                message: "m".into(),
                status: Some(401),
                local_key: None,
                local_param: None,
                retryable: None,
            }),
            ..Default::default()
        };
        let fragments = assistant_fragments(&error, Locale::EN_US);
        assert_eq!(
            fragments[0]["content"],
            crate::translate(Locale::EN_US, "reply.invalid.api.key")
        );

        let usage_reply = AssistantMessage {
            usage: Some(crate::domain::types::MessageUsage {
                input_tokens: 1,
                cache_creation_input_tokens: 2,
                cache_read_input_tokens: 3,
                output_tokens: 4,
            }),
            ..Default::default()
        };
        assert_eq!(context_tokens(&usage_reply), 10);
        assert_eq!(context_tokens(&AssistantMessage::default()), 0);
        assert_eq!(
            iso_or_null(Some("2025-01-02T03:04:05Z")),
            Value::String("2025-01-02T03:04:05Z".into())
        );
        assert_eq!(iso_or_null(Some("invalid")), Value::Null);
        assert_eq!(iso_or_null(None), Value::Null);
    }

    #[test]
    fn exports_referenced_images_once_and_dedupes_cross_session() {
        let png = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
        let first = sample_session();
        let mut second = sample_session();
        second.id = "session-2".into();
        let mut loads = 0;
        let bytes = write_archive(&[first, second], crate::domain::settings::zh_cn(), |id| {
            loads += 1;
            (id == "img1").then(|| png.clone())
        })
        .unwrap();
        assert_eq!(loads, 1);
        let parsed = parse_archive(&bytes).unwrap();
        assert_eq!(parsed.sessions.len(), 2);
        assert_eq!(parsed.images.len(), 1);
        assert_eq!(parsed.images[0].bytes, png);
        for session in &parsed.sessions {
            let user = session.messages[0].as_user().unwrap();
            assert_eq!(user.files[0].mime_type, "image/png");
        }

        let missing = write_archive(&[sample_session()], crate::domain::settings::zh_cn(), |_| None)
            .unwrap();
        let parsed = parse_archive(&missing).unwrap();
        assert!(parsed.images.is_empty());
    }

    #[test]
    fn rejects_malformed_import_structures() {
        let manifest = serde_json::to_vec(&json!({"export_format_version": 3})).unwrap();
        let index_entry = json!({
            "id": "s1",
            "title": null,
            "pinned": false,
            "message_count": 0,
            "inserted_at": "2025-01-01T00:00:00Z",
            "updated_at": "2025-01-01T00:00:00Z"
        });

        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            (INDEX_PATH, b"not json"),
        ]);
        assert_eq!(parse_archive(&archive).err(), Some(BackupError::InvalidJson));

        let missing_session = serde_json::to_vec(&json!([index_entry])).unwrap();
        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            (INDEX_PATH, missing_session.as_slice()),
        ]);
        assert_eq!(parse_archive(&archive).err(), Some(BackupError::Incomplete));

        let duplicate_index = serde_json::to_vec(&json!([index_entry, index_entry])).unwrap();
        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            (INDEX_PATH, duplicate_index.as_slice()),
        ]);
        assert_eq!(parse_archive(&archive).err(), Some(BackupError::Incomplete));

        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            (INDEX_PATH, b"{}"),
        ]);
        assert_eq!(parse_archive(&archive).err(), Some(BackupError::Incomplete));

        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            ("chat_sessions/s1.json", b"{}"),
        ]);
        assert_eq!(parse_archive(&archive).err(), Some(BackupError::Incomplete));

        let empty_index = serde_json::to_vec(&json!([])).unwrap();
        let archive = zip_entries(&[
            (MANIFEST_PATH, manifest.as_slice()),
            (INDEX_PATH, empty_index.as_slice()),
        ]);
        let parsed = parse_archive(&archive).unwrap();
        assert!(parsed.sessions.is_empty());
        assert!(parsed.images.is_empty());
    }
}
