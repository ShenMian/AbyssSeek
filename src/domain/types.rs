use serde::{Deserialize, Serialize};

pub const DEFAULT_MODEL: ChatModel = ChatModel::DeepseekFlash;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChatModel {
    #[default]
    DeepseekFlash,
    DeepseekV4Pro,
}

impl ChatModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeepseekFlash => "deepseek-flash",
            Self::DeepseekV4Pro => "deepseek-v4-pro",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextCitation {
    pub url: String,
    pub title: Option<String>,
    #[serde(default)]
    pub cited_text: String,
    #[serde(default)]
    pub encrypted_index: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerToolKind {
    Search,
    DeepSearch,
    ReadLink,
    ImageSearch,
    DeepImageSearch,
}

impl ServerToolKind {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "search" => Self::Search,
            "deep_search" => Self::DeepSearch,
            "read_link" => Self::ReadLink,
            "image_search" => Self::ImageSearch,
            "deep_image_search" => Self::DeepImageSearch,
            _ => return None,
        })
    }

    pub fn is_deep_search(self) -> bool {
        matches!(self, Self::DeepSearch | Self::DeepImageSearch)
    }

    pub fn is_image_search(self) -> bool {
        matches!(self, Self::ImageSearch | Self::DeepImageSearch)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ServerToolInput {
    Search {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        queries: Vec<String>,
    },
    OpenPage {
        url: String,
    },
    FindInPage {
        url: String,
        pattern: String,
    },
    ReadLink {
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerToolUseBlock {
    pub id: String,
    pub name: String,
    pub input: ServerToolInput,
    pub kind: ServerToolKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSearchItem {
    Result {
        url: String,
        title: String,
        #[serde(default)]
        image_url: Option<String>,
        #[serde(default)]
        snippet: Option<String>,
        #[serde(default)]
        site_icon: Option<String>,
        #[serde(default)]
        site_name: Option<String>,
        #[serde(default)]
        encrypted_content: String,
        #[serde(default)]
        page_age: Option<String>,
    },
    Error {
        error_code: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearchToolResultBlock {
    pub tool_use_id: String,
    pub content: Vec<WebSearchItem>,
    pub kind: ServerToolKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFetchContent {
    Result {
        url: String,
        title: Option<String>,
        published_at: Option<String>,
        #[serde(default)]
        data: String,
    },
    Error {
        error_code: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebFetchToolResultBlock {
    pub tool_use_id: String,
    pub content: WebFetchContent,
    pub kind: ServerToolKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReplyBlock {
    Thinking {
        thinking: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_seconds: Option<f64>,
    },
    Text {
        text: String,
        #[serde(default)]
        citations: Vec<TextCitation>,
        #[serde(default)]
        is_template: bool,
    },
    ServerToolUse(ServerToolUseBlock),
    WebSearchToolResult(WebSearchToolResultBlock),
    WebFetchToolResult(WebFetchToolResultBlock),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    ToolUse,
    Refusal,
}

impl StopReason {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "end_turn" => Self::EndTurn,
            "max_tokens" => Self::MaxTokens,
            "tool_use" => Self::ToolUse,
            "refusal" => Self::Refusal,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MessageUsage {
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputBlockStart {
    Text {
        text: String,
        citations: Vec<TextCitation>,
    },
    Thinking {
        thinking: String,
        signature: Option<String>,
    },
    ServerToolUse(ServerToolUseBlock),
    WebSearchToolResult(WebSearchToolResultBlock),
    WebFetchToolResult(WebFetchToolResultBlock),
    ToolUse,
}

#[allow(clippy::enum_variant_names)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentBlockDelta {
    TextDelta(String),
    ThinkingDelta(String),
    SignatureDelta(String),
    CitationsDelta(TextCitation),
}

#[derive(Clone, Debug, PartialEq)]
pub enum MessageStreamEvent {
    MessageStart {
        message_id: String,
        model: String,
        usage: Option<MessageUsage>,
    },
    ContentBlockStart {
        index: u32,
        block: OutputBlockStart,
    },
    ContentBlockDelta {
        index: u32,
        delta: ContentBlockDelta,
    },
    ContentBlockStop {
        index: u32,
    },
    MessageDelta {
        stop_reason: StopReason,
        stop_details: Option<serde_json::Value>,
        title: Option<String>,
        usage: Option<MessageUsage>,
    },
    MessageStop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyStatus {
    Pending,
    Streaming,
    Done,
    Stopped,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiErrorKind {
    Http,
    Stream,
    Network,
    Interrupted,
    Protocol,
    Upload,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplyError {
    pub kind: ApiErrorKind,
    #[serde(default)]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Translation key and optional parameter for messages generated locally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_param: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retryable: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAttachment {
    pub id: String,
    pub server_id: Option<String>,
    #[serde(default)]
    pub image_size_checked: bool,
    pub name: String,
    pub size: u64,
    pub is_image: bool,
    #[serde(default)]
    pub mime_type: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserMessage {
    pub id: String,
    pub created_at: i64,
    pub content: String,
    #[serde(default)]
    pub files: Vec<FileAttachment>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub selected_child_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub id: String,
    pub created_at: i64,
    #[serde(default)]
    pub model: Option<ChatModel>,
    #[serde(default)]
    pub thinking: Option<bool>,
    #[serde(default)]
    pub search: Option<bool>,
    #[serde(default)]
    pub latest_reminder: Option<String>,
    #[serde(default)]
    pub prefix: bool,
    pub status: ReplyStatus,
    #[serde(default)]
    pub blocks: Vec<ReplyBlock>,
    #[serde(default)]
    pub stop_reason: Option<StopReason>,
    #[serde(default)]
    pub stop_details: Option<serde_json::Value>,
    #[serde(default)]
    pub usage: Option<MessageUsage>,
    #[serde(default)]
    pub error: Option<ReplyError>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub selected_child_id: Option<String>,
}

impl Default for AssistantMessage {
    fn default() -> Self {
        Self {
            id: String::new(),
            created_at: 0,
            model: Some(DEFAULT_MODEL),
            thinking: None,
            search: None,
            latest_reminder: None,
            prefix: true,
            status: ReplyStatus::Pending,
            blocks: Vec::new(),
            stop_reason: None,
            stop_details: None,
            usage: None,
            error: None,
            parent_id: None,
            selected_child_id: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    User(UserMessage),
    Assistant(AssistantMessage),
}

impl Message {
    pub fn id(&self) -> &str {
        match self {
            Self::User(m) => &m.id,
            Self::Assistant(m) => &m.id,
        }
    }

    pub fn role(&self) -> Role {
        match self {
            Self::User(_) => Role::User,
            Self::Assistant(_) => Role::Assistant,
        }
    }

    pub fn created_at(&self) -> i64 {
        match self {
            Self::User(m) => m.created_at,
            Self::Assistant(m) => m.created_at,
        }
    }

    pub fn parent_id(&self) -> Option<&str> {
        match self {
            Self::User(m) => m.parent_id.as_deref(),
            Self::Assistant(m) => m.parent_id.as_deref(),
        }
    }

    pub fn set_parent_id(&mut self, id: Option<String>) {
        match self {
            Self::User(m) => m.parent_id = id,
            Self::Assistant(m) => m.parent_id = id,
        }
    }

    pub fn selected_child_id(&self) -> Option<&str> {
        match self {
            Self::User(m) => m.selected_child_id.as_deref(),
            Self::Assistant(m) => m.selected_child_id.as_deref(),
        }
    }

    pub fn set_selected_child_id(&mut self, id: Option<String>) {
        match self {
            Self::User(m) => m.selected_child_id = id,
            Self::Assistant(m) => m.selected_child_id = id,
        }
    }

    pub fn as_user(&self) -> Option<&UserMessage> {
        match self {
            Self::User(m) => Some(m),
            Self::Assistant(_) => None,
        }
    }

    pub fn as_assistant(&self) -> Option<&AssistantMessage> {
        match self {
            Self::Assistant(m) => Some(m),
            Self::User(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub root_message_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

impl Session {
    pub fn new(id: impl Into<String>, now: i64) -> Self {
        Self {
            id: id.into(),
            title: String::new(),
            created_at: now,
            updated_at: now,
            messages: Vec::new(),
            root_message_id: None,
            pinned: false,
        }
    }

    pub fn summary(&self) -> SessionSummary {
        SessionSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            pinned: self.pinned,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub pinned: bool,
}

pub fn create_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_domain_enums() {
        assert_eq!(ChatModel::DeepseekFlash.as_str(), "deepseek-flash");
        assert_eq!(ChatModel::DeepseekV4Pro.as_str(), "deepseek-v4-pro");
        assert_eq!(
            serde_json::to_string(&ChatModel::DeepseekV4Pro).unwrap(),
            "\"deepseek-v4-pro\""
        );
        assert_eq!(
            serde_json::from_str::<ChatModel>("\"deepseek-flash\"").unwrap(),
            ChatModel::DeepseekFlash
        );
        assert!(serde_json::from_str::<ChatModel>("\"unknown\"").is_err());

        for (raw, kind) in [
            ("search", ServerToolKind::Search),
            ("deep_search", ServerToolKind::DeepSearch),
            ("read_link", ServerToolKind::ReadLink),
            ("image_search", ServerToolKind::ImageSearch),
            ("deep_image_search", ServerToolKind::DeepImageSearch),
        ] {
            assert_eq!(ServerToolKind::parse(raw), Some(kind));
        }
        assert_eq!(ServerToolKind::parse("other"), None);
        assert!(ServerToolKind::DeepSearch.is_deep_search());
        assert!(ServerToolKind::DeepImageSearch.is_deep_search());
        assert!(!ServerToolKind::Search.is_deep_search());
        assert!(ServerToolKind::ImageSearch.is_image_search());
        assert!(ServerToolKind::DeepImageSearch.is_image_search());
        assert!(!ServerToolKind::ReadLink.is_image_search());

        for (raw, reason) in [
            ("end_turn", StopReason::EndTurn),
            ("max_tokens", StopReason::MaxTokens),
            ("tool_use", StopReason::ToolUse),
            ("refusal", StopReason::Refusal),
        ] {
            assert_eq!(StopReason::parse(raw), Some(reason));
        }
        assert_eq!(StopReason::parse("other"), None);
        assert_eq!(
            serde_json::to_string(&ReplyStatus::Stopped).unwrap(),
            "\"stopped\""
        );
        assert_eq!(
            serde_json::to_string(&ApiErrorKind::Interrupted).unwrap(),
            "\"interrupted\""
        );
    }

    #[test]
    fn exposes_message_accessors_and_mutators() {
        let mut user = Message::User(UserMessage {
            id: "u1".into(),
            created_at: 10,
            content: "hi".into(),
            files: Vec::new(),
            parent_id: Some("p".into()),
            selected_child_id: Some("a1".into()),
        });
        assert_eq!(user.id(), "u1");
        assert_eq!(user.role(), Role::User);
        assert_eq!(user.created_at(), 10);
        assert_eq!(user.parent_id(), Some("p"));
        assert_eq!(user.selected_child_id(), Some("a1"));
        assert!(user.as_user().is_some());
        assert!(user.as_assistant().is_none());
        user.set_parent_id(None);
        user.set_selected_child_id(Some("a2".into()));
        assert_eq!(user.parent_id(), None);
        assert_eq!(user.selected_child_id(), Some("a2"));

        let mut assistant = Message::Assistant(AssistantMessage {
            id: "a1".into(),
            created_at: 20,
            ..Default::default()
        });
        assert_eq!(assistant.id(), "a1");
        assert_eq!(assistant.role(), Role::Assistant);
        assert_eq!(assistant.created_at(), 20);
        assert!(assistant.as_user().is_none());
        assert!(assistant.as_assistant().is_some());
        assistant.set_parent_id(Some("u1".into()));
        assert_eq!(assistant.parent_id(), Some("u1"));
    }

    #[test]
    fn fills_serde_defaults_for_new_sessions_and_attachments() {
        let user: UserMessage =
            serde_json::from_str(r#"{"id":"u","created_at":1,"content":"hi"}"#).unwrap();
        assert!(user.files.is_empty());
        assert_eq!(user.parent_id, None);
        assert_eq!(user.selected_child_id, None);

        let reply: AssistantMessage =
            serde_json::from_str(r#"{"id":"a","created_at":2,"status":"done"}"#).unwrap();
        assert_eq!(reply.model, None);
        assert!(!reply.prefix);
        assert_eq!(reply.status, ReplyStatus::Done);
        assert!(reply.blocks.is_empty());
        assert_eq!(reply.thinking, None);
        assert_eq!(reply.error, None);

        let error: ReplyError = serde_json::from_str(r#"{"kind":"network"}"#).unwrap();
        assert_eq!(error.kind, ApiErrorKind::Network);
        assert!(error.message.is_empty());
        assert_eq!(error.status, None);
        assert_eq!(error.retryable, None);

        let session: Session = serde_json::from_str(
            r#"{"id":"s","title":"t","created_at":0,"updated_at":0,"messages":[]}"#,
        )
        .unwrap();
        assert_eq!(session.root_message_id, None);
        assert!(!session.pinned);

        let attachment: FileAttachment = serde_json::from_str(
            r#"{"id":"f","server_id":null,"name":"a.txt","size":3,"is_image":false}"#,
        )
        .unwrap();
        assert!(!attachment.image_size_checked);
        assert!(attachment.mime_type.is_empty());

        let mut created = Session::new("s1", 42);
        created.title = "Title".into();
        created.pinned = true;
        let summary = created.summary();
        assert_eq!(summary.id, "s1");
        assert_eq!(summary.title, "Title");
        assert_eq!(summary.created_at, 42);
        assert_eq!(summary.updated_at, 42);
        assert!(summary.pinned);
        assert!(!create_id().is_empty());
        assert!(now_ms() > 0);
    }
}
