use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use nsh_base::text_view::CustomNode;
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use crate::api::client::{CancelToken, verify_api_key};
use crate::api::error::{ApiCondition, classify_api_error};
use crate::domain::branches::{
    clone_session, get_visible_message_ids, get_visible_messages, message_versions,
    normalize_session,
};
use crate::domain::reply::settle_reply;
use crate::domain::search::SearchResult;
use crate::domain::settings::{
    DEFAULT_CODE_FONT, DEFAULT_UI_FONT, NavStyle, Settings, ThemePreference, ThinkingEffort,
    TtsVoice, UserLocation, from_system_locale, normalize_api_origin, zh_cn,
};
use crate::domain::view::Source;
use crate::domain::types::{
    AssistantMessage, FileAttachment, Message, ReplyStatus, Session, SessionSummary, UserMessage,
    create_id, now_ms,
};
use crate::platform::audio::{PcmPlayer, RecorderHandle};
use crate::storage::db::{Draft, DraftAttachment, StorageHandle};

mod archive;
mod files;
mod history_search;
mod replies;
mod speech;
mod stream;
mod title;

pub use files::{accepted_extensions, draft_error_text, format_bytes, upload_purpose};

const MAX_CACHED_SESSIONS: usize = 8;
const MAX_CONCURRENT_UPLOADS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadTask {
    Uploading,
    Ready(String),
    Failed {
        key: String,
        param: Option<String>,
        retryable: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastMessage {
    pub id: u64,
    pub text: String,
    pub kind: ToastKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Fonts,
    Data,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceInputStatus {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadAloudStatus {
    #[default]
    Idle,
    Loading,
    Playing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadAloudState {
    pub message_id: Option<String>,
    pub status: ReadAloudStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchPanelState {
    pub entry: Option<String>,
    pub sources: Vec<Source>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistorySearchStatus {
    #[default]
    Idle,
    Searching,
    LoadingMore,
    SuccessMore,
    SuccessEnd,
    Failed,
    InvalidQuery,
    Timeout,
    RateLimited,
}

impl HistorySearchStatus {
    pub fn is_loading(self) -> bool {
        matches!(self, Self::Searching | Self::LoadingMore)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistorySearchState {
    pub query: String,
    pub results: Vec<SearchResult>,
    pub seen_keys: HashSet<String>,
    pub cursor: Option<String>,
    pub status: HistorySearchStatus,
    pub slow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFocus {
    pub session_id: String,
    pub message_id: String,
    pub nonce: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditState {
    pub session_id: String,
    pub message_id: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlightRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SendFlight {
    pub token: u64,
    pub session_id: String,
    pub message_id: String,
    pub text: String,
    pub from: FlightRect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MarkdownPreview {
    Code {
        language: Option<String>,
        code: String,
    },
    Table {
        node: CustomNode,
        sources: Vec<Source>,
    },
}

#[derive(Clone, Debug)]
pub struct IncomingFile {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub attachments: Vec<DraftAttachment>,
    pub files: Vec<FileAttachment>,
    pub created_at: i64,
}

#[derive(Clone)]
struct ReplyRequest {
    history: Vec<Message>,
    question: UserMessage,
    prefix: Option<AssistantMessage>,
}

#[derive(Clone, Copy)]
pub struct AppStore {
    pub storage: Stored<StorageHandle>,
    pub settings: Signal<Settings>,
    pub locale: Signal<Locale>,
    pub ready: Signal<bool>,
    pub init_error: Signal<bool>,
    pub sessions: Signal<Vec<SessionSummary>>,
    pub active_id: Signal<Option<String>>,
    pub cache: Signal<HashMap<String, Session>>,
    pub branch_revision: Signal<u64>,
    pub session_loading: Signal<bool>,
    pub session_error: Signal<bool>,
    pub drafts: Signal<Vec<(String, Draft)>>,
    pub queues: Signal<HashMap<String, Vec<QueuedMessage>>>,
    pub uploads: Signal<Vec<(String, UploadTask)>>,
    pub streaming: Signal<Vec<String>>,
    pub toast: Signal<Option<ToastMessage>>,
    pub settings_open: Signal<bool>,
    pub settings_section: Signal<SettingsSection>,
    pub drawer_open: Signal<bool>,
    pub importing_history: Signal<bool>,
    pub import_progress: Signal<Option<(usize, usize)>>,
    pub import_status: Signal<Option<(String, bool)>>,
    pub export_status: Signal<Option<(String, bool)>>,
    pub exporting_history: Signal<bool>,
    pub import_confirm_path: Signal<Option<PathBuf>>,
    pub history_delete_open: Signal<bool>,
    pub history_deleting: Signal<bool>,
    pub delete_session_busy: Signal<bool>,
    pub api_key_draft: Signal<String>,
    pub api_key_verifying: Signal<bool>,
    pub api_key_editing: Signal<bool>,
    pub api_key_failure: Signal<Option<String>>,
    pub save_error: Signal<bool>,
    pub previews: Signal<HashMap<String, String>>,
    pub preview_failed: Signal<HashSet<String>>,
    pub preview: Signal<Option<MarkdownPreview>>,
    pub rename_target: Signal<Option<(String, String)>>,
    pub auto_renaming: Signal<HashSet<String>>,
    pub delete_target: Signal<Option<String>>,
    pub editing: Signal<Option<EditState>>,
    pub search_panel: Signal<SearchPanelState>,
    pub history_search_input: Signal<String>,
    pub history_search: Signal<HistorySearchState>,
    pub pending_focus: Signal<Option<MessageFocus>>,
    pub message_focus: Signal<Option<MessageFocus>>,
    pub voice_status: Signal<VoiceInputStatus>,
    pub voice_seconds: Signal<u64>,
    pub read_aloud: Signal<ReadAloudState>,
    pub send_flight: Signal<Option<SendFlight>>,
    pub send_flight_target: Signal<Option<(u64, FlightRect)>>,
    rename_original: Stored<String>,
    owner: Stored<Owner>,
    cache_order: Stored<Vec<String>>,
    upload_gate: Stored<Arc<tokio::sync::Semaphore>>,
    cancels: Stored<HashMap<String, CancelToken>>,
    auto_rename_cancels: Stored<HashMap<String, CancelToken>>,
    title_requests: Stored<HashSet<String>>,
    draft_save_generation: Stored<HashMap<String, u64>>,
    history_search_generation: Stored<u64>,
    focus_counter: Stored<u64>,
    send_flight_counter: Stored<u64>,
    toast_counter: Stored<u64>,
    selections: Stored<HashMap<String, (u32, u32)>>,
    recorder: Stored<Option<RecorderHandle>>,
    voice_op: Stored<u64>,
    voice_key: Stored<String>,
    voice_transcribe_cancel: Stored<Option<CancelToken>>,
    font_base_tokens: Stored<Option<nsh_core::element::Tokens>>,
    read_op: Stored<u64>,
    read_cancel: Stored<Option<CancelToken>>,
    player: Stored<Option<PcmPlayer>>,
}

impl AppStore {
    pub fn new() -> Self {
        let root = std::env::var_os("ABYSSSEEK_DATA_DIR")
            .map(PathBuf::from)
            .or_else(nsh_core::data_dir)
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join(format!("abyssseek-native-{}", uuid::Uuid::new_v4()))
            });
        if let Err(error) = std::fs::create_dir_all(&root) {
            log::error!("could not create data directory {}: {error}", root.display());
        }
        let storage = StorageHandle::open(root).unwrap_or_else(|error| {
            panic!("could not open the local database: {error}");
        });
        let settings = Settings::defaults(zh_cn());
        Self {
            storage: stored(storage),
            settings: signal(settings.clone()),
            locale: signal(settings.locale),
            ready: signal(false),
            init_error: signal(false),
            sessions: signal(Vec::new()),
            active_id: signal(None),
            cache: signal(HashMap::new()),
            branch_revision: signal(0),
            session_loading: signal(false),
            session_error: signal(false),
            drafts: signal(Vec::new()),
            queues: signal(HashMap::new()),
            uploads: signal(Vec::new()),
            streaming: signal(Vec::new()),
            toast: signal(None),
            settings_open: signal(false),
            settings_section: signal(SettingsSection::General),
            drawer_open: signal(false),
            importing_history: signal(false),
            import_progress: signal(None),
            import_status: signal(None),
            export_status: signal(None),
            exporting_history: signal(false),
            import_confirm_path: signal(None),
            history_delete_open: signal(false),
            history_deleting: signal(false),
            delete_session_busy: signal(false),
            api_key_draft: signal(String::new()),
            api_key_verifying: signal(false),
            api_key_editing: signal(false),
            api_key_failure: signal(None),
            save_error: signal(false),
            previews: signal(HashMap::new()),
            preview_failed: signal(HashSet::new()),
            preview: signal(None),
            rename_target: signal(None),
            auto_renaming: signal(HashSet::new()),
            delete_target: signal(None),
            editing: signal(None),
            search_panel: signal(SearchPanelState::default()),
            history_search_input: signal(String::new()),
            history_search: signal(HistorySearchState::default()),
            pending_focus: signal(None),
            message_focus: signal(None),
            voice_status: signal(VoiceInputStatus::Idle),
            voice_seconds: signal(0),
            read_aloud: signal(ReadAloudState::default()),
            send_flight: signal(None),
            send_flight_target: signal(None),
            rename_original: stored(String::new()),
            owner: stored(Owner::current()),
            cache_order: stored(Vec::new()),
            upload_gate: stored(Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_UPLOADS))),
            cancels: stored(HashMap::new()),
            auto_rename_cancels: stored(HashMap::new()),
            title_requests: stored(HashSet::new()),
            draft_save_generation: stored(HashMap::new()),
            history_search_generation: stored(0),
            focus_counter: stored(0),
            send_flight_counter: stored(0),
            toast_counter: stored(0),
            selections: stored(HashMap::new()),
            recorder: stored(None),
            voice_op: stored(0),
            voice_key: stored(String::new()),
            voice_transcribe_cancel: stored(None),
            font_base_tokens: stored(None),
            read_op: stored(0),
            read_cancel: stored(None),
            player: stored(None),
        }
    }

    /// Spawns work owned by the app root, so it survives view remounts.
    fn spawn_task(self, future: impl Future<Output = ()> + 'static) {
        let owner = self.owner.get();
        owner.run(|| {
            spawn(future);
        });
    }

    pub fn locale(&self) -> Locale {
        self.locale.get()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.storage.get().root().to_path_buf()
    }

    pub fn settings_snapshot(&self) -> Settings {
        self.settings.with(|settings| settings.clone())
    }

    pub fn apply_appearance(&self) {
        let preference = self.settings.with(|settings| settings.theme_preference);
        set_color_scheme(match preference {
            ThemePreference::Light => Appearance::Light,
            ThemePreference::Dark => Appearance::Dark,
            ThemePreference::System => Appearance::System,
        });
    }

    /// The UI font family in effect: the custom one, else the default stack.
    pub fn ui_font_family(&self) -> SharedString {
        self.settings
            .with(|settings| settings.ui_font.clone())
            .map(SharedString::from)
            .unwrap_or_else(|| SharedString::from(DEFAULT_UI_FONT))
    }

    /// The code font family in effect: the custom one, else the default stack.
    pub fn code_font_family(&self) -> SharedString {
        self.settings
            .with(|settings| settings.code_font.clone())
            .map(SharedString::from)
            .unwrap_or_else(|| SharedString::from(DEFAULT_CODE_FONT))
    }

    /// Points the `font-sans`/`font-mono` theme tokens at the configured
    /// fonts, so text that takes the theme default (popups, platform
    /// controls) follows the same choice as the explicitly bound elements.
    /// The tokens as first seen are kept to restore every other token.
    pub fn apply_fonts(&self) {
        let (ui_font, code_font) =
            self.settings
                .with_untracked(|settings| (settings.ui_font.clone(), settings.code_font.clone()));
        let mut tokens = self
            .font_base_tokens
            .with(|base| base.clone())
            .unwrap_or_else(|| {
                let base = (*nsh_core::element::tokens()).clone();
                self.font_base_tokens
                    .with(|slot| *slot = Some(base.clone()));
                base
            });
        tokens.set_font(
            nsh_core::element::FONT_SANS,
            ui_font.unwrap_or_else(|| DEFAULT_UI_FONT.to_owned()),
        );
        tokens.set_font(
            nsh_core::element::FONT_MONO,
            code_font.unwrap_or_else(|| DEFAULT_CODE_FONT.to_owned()),
        );
        nsh_core::element::set_tokens(tokens);
    }

    /// Applies the saved text size, or follows the system size when none is set.
    pub fn apply_font_scale(&self) {
        let scale = self
            .settings
            .with_untracked(|settings| settings.font_size_index())
            .map(crate::domain::settings::font_size_scale);
        nsh_core::element::set_font_scale(scale);
    }

    pub fn initialize(self) {
        let open_settings_on_startup = !crate::app::layout::is_mobile();
        self.spawn_task(async move {
            let storage = self.storage.get();
            let system_locale = from_system_locale(nsh_core::element::locale());
            let loaded = blocking(move || {
                let settings = storage.load_settings(system_locale)?;
                let sessions = storage.list_sessions()?;
                let drafts = storage.load_drafts()?;
                Ok::<_, String>((settings, sessions, drafts))
            })
            .await;
            match loaded {
                Ok(Ok((settings, sessions, drafts))) => {
                    let mut uploads = Vec::new();
                    let mut preview_ids = Vec::new();
                    for (_, draft) in &drafts {
                        for attachment in &draft.attachments {
                            if let Some(server_id) = &attachment.server_id {
                                uploads.push((
                                    attachment.id.clone(),
                                    UploadTask::Ready(server_id.clone()),
                                ));
                            } else {
                                uploads.push((
                                    attachment.id.clone(),
                                    UploadTask::Failed {
                                        key: "upload.file.status.failed".into(),
                                        param: None,
                                        retryable: true,
                                    },
                                ));
                            }
                            if attachment.is_image {
                                preview_ids.push(attachment.id.clone());
                            }
                        }
                    }
                    let needs_api_key = !settings.has_api_key();
                    nsh_core::i18n::set_locale(Some(settings.locale));
                    batch(|| {
                        self.settings.set(settings.clone());
                        self.locale.set(settings.locale);
                        self.sessions.set(sessions);
                        self.drafts.set(drafts);
                        self.uploads.set(uploads);
                        self.ready.set(true);
                        self.init_error.set(false);
                    });
                    self.apply_appearance();
                    self.apply_fonts();
                    self.apply_font_scale();
                    if needs_api_key && open_settings_on_startup {
                        self.open_settings(SettingsSection::Data);
                    }
                    if !preview_ids.is_empty() {
                        self.load_previews(preview_ids);
                    }
                }
                _ => {
                    self.init_error.set(true);
                }
            }
        });
    }

    pub fn retry_initialize(self) {
        self.init_error.set(false);
        self.initialize();
    }

    pub fn show_toast(self, text: impl Into<String>, kind: ToastKind) {
        let id = self.toast_counter.with(|counter| {
            *counter += 1;
            *counter
        });
        let message = ToastMessage {
            id,
            text: text.into(),
            kind,
        };
        self.toast.set(Some(message));
        self.spawn_task(async move {
            timer(Duration::from_millis(3000)).await;
            if self.toast.with(|current| current.as_ref().is_some_and(|t| t.id == id)) {
                self.toast.set(None);
            }
        });
    }

    pub fn toast_key(self, key: &str) {
        let text = crate::translate(self.locale(), key).to_owned();
        self.show_toast(text, ToastKind::Error);
    }

    pub fn history_busy(&self) -> bool {
        self.importing_history.with(|busy| *busy)
            || self.exporting_history.with(|busy| *busy)
            || self.history_deleting.with(|busy| *busy)
    }

    pub fn open_code_preview(self, language: Option<String>, code: String) {
        self.preview.set(Some(MarkdownPreview::Code { language, code }));
    }

    pub fn open_table_preview(self, node: CustomNode, sources: Vec<Source>) {
        self.preview
            .set(Some(MarkdownPreview::Table { node, sources }));
    }

    pub fn close_preview(self) {
        self.preview.set(None);
    }

    fn reset_settings_state(self) {
        self.import_status.set(None);
        self.export_status.set(None);
        self.import_confirm_path.set(None);
        self.history_delete_open.set(false);
        self.api_key_draft.set(String::new());
        self.api_key_verifying.set(false);
        self.api_key_editing.set(false);
        self.api_key_failure.set(None);
    }

    pub fn open_settings(self, section: SettingsSection) {
        if !self.settings_open.with(|open| *open) {
            self.reset_settings_state();
        }
        self.settings_section.set(section);
        self.close_drawer();
        self.settings_open.set(true);
    }

    pub fn open_drawer(self) {
        self.drawer_open.set(true);
    }

    pub fn close_drawer(self) {
        if self.drawer_open.with(|open| *open) {
            self.drawer_open.set(false);
        }
        if self.history_search_input.with(|query| !query.is_empty())
            || self.history_search.with(|state| state.status != HistorySearchStatus::Idle)
        {
            self.clear_history_search();
        }
    }

    pub fn set_settings_section(self, section: SettingsSection) {
        self.settings_section.set(section);
    }

    pub fn close_settings(self) {
        if self.history_deleting.with(|busy| *busy) {
            return;
        }
        self.settings_open.set(false);
        self.reset_settings_state();
    }

    pub fn open_rename(self, id: String, current_title: String) {
        self.cancel_auto_rename(&id);
        self.rename_original.replace(current_title.clone());
        self.rename_target.set(Some((id, current_title)));
    }

    pub fn close_rename(self) {
        self.rename_target.set(None);
    }

    pub fn update_rename_text(self, text: String) {
        self.rename_target.update(|target| {
            if let Some((_, title)) = target {
                *title = text;
            }
        });
    }

    pub fn confirm_rename(self) {
        let target = self.rename_target.with(|target| target.clone());
        self.rename_target.set(None);
        if let Some((id, title)) = target {
            let title = title.trim();
            if !title.is_empty() && title != self.rename_original.get().as_str() {
                self.rename_session(id, title.to_owned());
            }
        }
    }

    pub fn open_delete_confirm(self, id: String) {
        self.delete_session_busy.set(false);
        self.delete_target.set(Some(id));
    }

    pub fn close_delete_confirm(self) {
        if !self.delete_session_busy.with(|busy| *busy) {
            self.delete_target.set(None);
        }
    }

    pub fn confirm_delete(self) {
        if self.delete_session_busy.with(|busy| *busy)
            || self.importing_history.with(|busy| *busy)
        {
            return;
        }
        let Some(id) = self.delete_target.with(|target| target.clone()) else {
            return;
        };
        let store = self;
        self.delete_session_busy.set(true);
        self.stop_read_aloud();
        self.cancel_voice_input();
        self.stop_reply(&id);
        self.cancel_auto_rename(&id);
        self.spawn_task(async move {
            let storage = store.storage.get();
            let delete_id = id.clone();
            let result = blocking(move || storage.delete_session(&delete_id)).await;
            store.delete_session_busy.set(false);
            match result {
                Ok(Ok(())) => {
                    store.finalize_deleted_session(id.clone());
                    if store.delete_target.with(|target| target.as_deref() == Some(id.as_str())) {
                        store.delete_target.set(None);
                    }
                }
                Ok(Err(error)) => {
                    log::error!("delete session failed: {error}");
                    store.toast_key("session.delete.failed");
                }
                Err(_) => {
                    store.toast_key("session.delete.failed");
                }
            }
        });
    }

    fn finalize_deleted_session(self, id: String) {
        self.cancel_auto_rename(&id);
        let draft = self.take_draft(&id);
        let draft_ids: Vec<String> = draft.attachments.iter().map(|a| a.id.clone()).collect();
        let mut file_ids = draft_ids.clone();
        let image_ids = self.cache.with(|cache| {
            let collect = |session: &Session| {
                session
                    .messages
                    .iter()
                    .filter_map(|message| match message {
                        Message::User(user) => Some(
                            user.files
                                .iter()
                                .filter(|file| file.is_image)
                                .map(|file| file.id.clone()),
                        ),
                        Message::Assistant(_) => None,
                    })
                    .flatten()
                    .collect::<Vec<_>>()
            };
            let Some(session) = cache.get(&id) else {
                return Vec::new();
            };
            let mut image_ids = collect(session);
            for (other_id, other) in cache {
                if other_id == &id {
                    continue;
                }
                let shared: HashSet<String> = collect(other).into_iter().collect();
                image_ids.retain(|file_id| !shared.contains(file_id));
            }
            image_ids
        });
        file_ids.extend(image_ids);
        self.forget_previews(&file_ids);
        if !draft_ids.is_empty() {
            let storage = self.storage.get();
            self.spawn_task(async move {
                let _ = blocking(move || {
                    for id in draft_ids {
                        let _ = storage.delete_original(&id);
                    }
                })
                .await;
            });
        }
        let was_active = self.active_id.with(|active| active.as_deref() == Some(id.as_str()));
        batch(|| {
            self.sessions.update(|sessions| sessions.retain(|s| s.id != id));
            self.cache.update(|cache| {
                cache.remove(&id);
            });
            self.selections.with(|selections| {
                selections.remove(&id);
            });
            self.queues.update(|queues| {
                queues.remove(&id);
            });
            if self
                .pending_focus
                .with(|focus| focus.as_ref().is_some_and(|focus| focus.session_id == id))
            {
                self.pending_focus.set(None);
            }
            if self
                .message_focus
                .with(|focus| focus.as_ref().is_some_and(|focus| focus.session_id == id))
            {
                self.message_focus.set(None);
            }
            if was_active {
                self.active_id.set(None);
                self.session_loading.set(false);
            }
        });
        self.cache_order.with(|order| order.retain(|item| item != &id));
        self.bump_branch_revision();
    }

    pub fn toggle_search_panel(self, entry: String, sources: Vec<Source>) {
        self.search_panel.update(move |state| {
            if state.entry.as_deref() == Some(entry.as_str()) {
                *state = SearchPanelState::default();
            } else {
                *state = SearchPanelState {
                    entry: Some(entry),
                    sources,
                };
            }
        });
    }

    pub fn close_search_panel(self) {
        self.search_panel.update(|state| {
            if state.entry.is_some() || !state.sources.is_empty() {
                *state = SearchPanelState::default();
            }
        });
    }

    pub fn begin_edit(self, session_id: String, message_id: String, text: String) {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(&session_id) {
            return;
        }
        self.editing.set(Some(EditState {
            session_id,
            message_id,
            text,
        }));
    }

    pub fn set_edit_text(self, text: String) {
        self.editing.update(|state| {
            if let Some(state) = state {
                state.text = text;
            }
        });
    }

    pub fn cancel_edit(self) {
        self.editing.set(None);
    }

    pub fn confirm_edit(self) {
        let Some(state) = self.editing.with(|state| state.clone()) else {
            return;
        };
        if self.importing_history.with(|busy| *busy) || self.is_streaming(&state.session_id) {
            return;
        }
        let has_files = self.session_by_id(&state.session_id).is_some_and(|session| {
            get_visible_messages(&session)
                .iter()
                .find(|message| message.id() == state.message_id)
                .and_then(|message| message.as_user())
                .is_some_and(|user| !user.files.is_empty())
        });
        if state.text.trim().is_empty() && !has_files {
            return;
        }
        if !self.ensure_api_key() {
            return;
        }
        if self.edit_message(&state.session_id, &state.message_id, &state.text) {
            self.editing.set(None);
        }
    }

    pub fn ensure_api_key(self) -> bool {
        if self.settings.with(|settings| settings.has_api_key()) {
            return true;
        }
        if !self.settings_open.with(|open| *open)
            || self.settings_section.with(|section| *section != SettingsSection::Data)
        {
            self.open_settings(SettingsSection::Data);
        }
        false
    }

    fn update_settings(self, update: impl FnOnce(&mut Settings)) -> Settings {
        let mut next = self.settings_snapshot();
        let previous_locale = next.locale;
        update(&mut next);
        self.settings.set(next.clone());
        if next.locale != previous_locale {
            self.locale.set(next.locale);
        }
        let storage = self.storage.get();
        let to_save = next.clone();
        self.spawn_task(async move {
            let _ = blocking(move || storage.save_settings(to_save)).await;
        });
        next
    }

    pub fn set_locale(self, locale: Locale) {
        self.update_settings(|settings| settings.locale = locale);
        nsh_core::i18n::set_locale(Some(locale));
    }

    pub fn set_theme_preference(self, preference: ThemePreference) {
        self.update_settings(|settings| settings.theme_preference = preference);
        self.apply_appearance();
    }

    pub fn set_ui_font(self, font: Option<String>) {
        self.update_settings(|settings| settings.ui_font = font);
        self.apply_fonts();
    }

    pub fn set_code_font(self, font: Option<String>) {
        self.update_settings(|settings| settings.code_font = font);
        self.apply_fonts();
    }

    pub fn set_font_size(self, index: Option<u8>) {
        let index = index.map(|index| {
            crate::domain::settings::clamp_font_size_index(usize::from(index)) as u8
        });
        self.update_settings(|settings| settings.font_size = index);
        self.apply_font_scale();
    }

    pub fn set_tts_voice(self, voice: TtsVoice) {
        self.update_settings(|settings| settings.tts_voice = voice);
    }

    pub fn set_location(self, location: Option<UserLocation>) {
        let normalized = location.and_then(UserLocation::normalize);
        self.update_settings(|settings| settings.location = normalized);
    }

    pub fn set_thinking(self, value: bool) {
        self.update_settings(|settings| settings.thinking = value);
    }

    pub fn set_thinking_effort(self, effort: ThinkingEffort) {
        self.update_settings(|settings| settings.thinking_effort = effort);
    }

    pub fn set_nav_style(self, style: NavStyle) {
        self.update_settings(|settings| settings.nav_style = style);
    }

    pub fn set_search(self, value: bool) {
        self.update_settings(|settings| settings.search = value);
    }

    pub fn set_sider_collapsed(self, value: bool) {
        self.update_settings(|settings| settings.sider_collapsed = value);
    }

    /// Changes the API origin; any change clears the stored key and leaves history untouched.
    pub fn set_api_origin(self, input: &str) -> Result<String, crate::domain::settings::OriginError> {
        let origin = normalize_api_origin(input)?;
        let current = self.settings.with(|settings| settings.api_origin.clone());
        if origin != current {
            self.update_settings(|settings| {
                settings.api_origin = origin.clone();
                settings.api_key = None;
            });
            let text = crate::translate(self.locale(), "api.origin.saved").to_owned();
            self.show_toast(text, ToastKind::Info);
        }
        Ok(origin)
    }

    pub fn set_api_key(self, api_key: Option<String>) {
        let cleaned = api_key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty());
        self.update_settings(|settings| settings.api_key = cleaned);
    }

    /// Verifies a key against `GET /models`; returns the localized error on failure.
    pub async fn verify_and_save_api_key(self, key: String) -> Result<(), String> {
        let origin = self.settings.with(|settings| settings.api_origin.clone());
        let key = key.trim().to_owned();
        let origin_for_task = origin.clone();
        let key_for_task = key.clone();
        let result = background(async move { verify_api_key(&origin_for_task, &key_for_task).await })
            .await
            .map_err(|error| error.to_string())?;
        match result {
            Ok(()) => {
                self.set_api_key(Some(key));
                Ok(())
            }
            Err(error) => {
                let locale = self.locale();
                Err(match classify_api_error(&error) {
                    ApiCondition::Unauthorized => crate::translate(locale, "api.key.invalid").to_owned(),
                    ApiCondition::Network => crate::translate(locale, "common.network.error.toast").to_owned(),
                    _ => crate::translate_args(
                        locale,
                        "api.key.verification.failed",
                        &[("message", &error.message)],
                    ),
                })
            }
        }
    }

    // -----------------------------------------------------------------------
    // Sessions and cache
    // -----------------------------------------------------------------------

    pub fn session_by_id(&self, id: &str) -> Option<Session> {
        self.cache.with(|cache| cache.get(id).cloned())
    }

    pub fn session_by_id_untracked(&self, id: &str) -> Option<Session> {
        self.cache.with_untracked(|cache| cache.get(id).cloned())
    }

    pub fn visible_message_ids(&self, id: &str) -> Vec<String> {
        self.cache.with_untracked(|cache| {
            cache
                .get(id)
                .map(get_visible_message_ids)
                .unwrap_or_default()
        })
    }

    pub fn message_by_id(&self, session_id: &str, message_id: &str) -> Option<Message> {
        self.cache.with(|cache| {
            cache
                .get(session_id)
                .and_then(|session| session.messages.iter().find(|message| message.id() == message_id))
                .cloned()
        })
    }

    pub fn message_is_live(&self, session_id: &str, message_id: &str) -> bool {
        self.cache.with(|cache| {
            cache
                .get(session_id)
                .and_then(|session| session.messages.iter().find(|message| message.id() == message_id))
                .and_then(|message| message.as_assistant())
                .is_some_and(|reply| matches!(reply.status, ReplyStatus::Pending | ReplyStatus::Streaming))
        })
    }

    pub fn visible_messages_untracked(&self, id: &str) -> Option<Vec<Message>> {
        self.cache.with_untracked(|cache| {
            cache.get(id).map(get_visible_messages)
        })
    }

    pub fn session_allows_new_reply(&self, id: &str) -> bool {
        self.cache.with_untracked(|cache| {
            cache.get(id).is_some_and(|session| {
                !session.messages.iter().any(|message| {
                    message
                        .as_assistant()
                        .is_some_and(|reply| matches!(reply.status, ReplyStatus::Pending | ReplyStatus::Streaming))
                })
            })
        })
    }

    pub fn session_title_is_empty(&self, id: &str) -> bool {
        self.cache.with_untracked(|cache| {
            cache.get(id).is_some_and(|session| session.title.is_empty())
        })
    }

    pub fn message_versions(&self, session_id: &str, message_id: &str) -> (Vec<String>, usize) {
        self.cache.with_untracked(|cache| {
            cache
                .get(session_id)
                .map(|session| message_versions(session, message_id))
                .unwrap_or_default()
        })
    }

    fn bump_branch_revision(self) {
        self.branch_revision.update(|revision| *revision = revision.wrapping_add(1));
    }

    pub fn is_streaming(&self, id: &str) -> bool {
        self.streaming.with(|ids| ids.iter().any(|item| item == id))
    }

    fn put_session(self, session: Session) {
        let session_id = session.id.clone();
        let summary = session.summary();
        let changed = {
            let previous = self.cache.with(|cache| cache.get(&session.id).map(|s| s.summary()));
            if let Some(previous) = previous {
                previous.title != summary.title
                    || previous.created_at != summary.created_at
                    || previous.updated_at != summary.updated_at
                    || previous.pinned != summary.pinned
            } else {
                true
            }
        };
        let mut protected: HashSet<String> = self.streaming.with(|ids| ids.iter().cloned().collect());
        if let Some(active) = self.active_id.with(|active| active.clone()) {
            protected.insert(active);
        }
        protected.insert(session_id.clone());
        self.cache_order.with(|order| {
            order.retain(|id| id != &session_id);
            order.push(session_id.clone());
        });
        let victims = self.cache_order.with(|order| {
            self.cache.with(|cache| {
                let mut remaining = cache.len() + usize::from(!cache.contains_key(&session_id));
                let mut victims = Vec::new();
                for id in order {
                    if remaining <= MAX_CACHED_SESSIONS {
                        break;
                    }
                    if id == &session_id || protected.contains(id) || !cache.contains_key(id) {
                        continue;
                    }
                    victims.push(id.clone());
                    remaining -= 1;
                }
                victims
            })
        });
        self.cache.update(|cache| {
            cache.insert(session.id.clone(), session);
            for victim in &victims {
                cache.remove(victim);
            }
        });
        if !victims.is_empty() {
            self.cache_order
                .with(|order| order.retain(|id| !victims.contains(id)));
        }
        self.bump_branch_revision();
        if changed {
            self.sessions.update(|sessions| {
                if let Some(existing) = sessions.iter_mut().find(|s| s.id == summary.id) {
                    *existing = summary.clone();
                } else {
                    sessions.push(summary.clone());
                }
                sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            });
        }
    }

    fn update_session(self, id: &str, update: impl FnOnce(&mut Session)) {
        let mut summary = None;
        let mut summary_changed = false;
        self.cache.update(|cache| {
            if let Some(session) = cache.get_mut(id) {
                let before = session.summary();
                update(session);
                let after = session.summary();
                summary_changed = before != after;
                summary = Some(after);
            }
        });
        if summary_changed {
            let summary = summary.expect("updated session summary");
            self.sessions.update(|sessions| {
                if let Some(existing) = sessions.iter_mut().find(|s| s.id == summary.id) {
                    *existing = summary;
                }
                sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            });
        }
    }

    pub fn persist_session_by_id(self, id: &str) {
        let Some(session) = self.session_by_id(id) else {
            return;
        };
        self.persist_session(session);
    }

    pub fn persist_session(self, session: Session) {
        let storage = self.storage.get();
        self.spawn_task(async move {
            let result = blocking(move || storage.save_session(session)).await;
            match result {
                Ok(Ok(())) => {
                    if self.save_error.with(|error| *error) {
                        self.save_error.set(false);
                    }
                }
                _ => {
                    self.save_error.set(true);
                }
            }
        });
    }

    pub fn retry_save_sessions(self) {
        let sessions: Vec<Session> = self.cache.with(|cache| cache.values().cloned().collect());
        let storage = self.storage.get();
        self.spawn_task(async move {
            let result = blocking(move || {
                for session in sessions {
                    storage.save_session(session)?;
                }
                Ok::<_, String>(())
            })
            .await;
            match result {
                Ok(Ok(())) => self.save_error.set(false),
                _ => self.save_error.set(true),
            }
        });
    }

    pub fn new_chat(self) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        self.stop_read_aloud();
        self.cancel_voice_input();
        self.close_drawer();
        self.pending_focus.set(None);
        self.message_focus.set(None);
        self.active_id.set(None);
        self.session_loading.set(false);
        self.session_error.set(false);
    }

    pub fn select_session(self, id: String) {
        self.select_session_internal(id, false);
    }

    fn select_session_internal(self, id: String, preserve_focus: bool) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        self.stop_read_aloud();
        self.cancel_voice_input();
        self.close_drawer();
        if !preserve_focus {
            self.pending_focus.set(None);
            self.message_focus.set(None);
        }
        let exists = self.sessions.with(|sessions| sessions.iter().any(|s| s.id == id));
        if !exists {
            return;
        }
        let already_loaded = self.cache.with(|cache| cache.contains_key(&id));
        self.active_id.set(Some(id.clone()));
        self.session_error.set(false);
        if already_loaded {
            self.cache_order.with(|order| {
                order.retain(|item| item != &id);
                order.push(id);
            });
            self.session_loading.set(false);
            return;
        }
        self.session_loading.set(true);
        let store = self;
        let load_id = id.clone();
        self.spawn_task(async move {
            let storage = store.storage.get();
            let load_id_for_task = load_id.clone();
            let loaded = blocking(move || storage.load_session(&load_id_for_task)).await;
            if store.active_id.with(|active| active.as_deref() != Some(load_id.as_str())) {
                return;
            }
            let failed_pending_focus = |store: AppStore| {
                if store.pending_focus.with(|focus| {
                    focus
                        .as_ref()
                        .is_some_and(|focus| focus.session_id == load_id)
                }) {
                    store.pending_focus.set(None);
                    store.toast_key("history.search.navigate.fail");
                }
            };
            match loaded {
                Ok(Ok(Some(mut session))) => {
                    let now = session.updated_at;
                    let mut dirty = false;
                    for message in &mut session.messages {
                        if let Message::Assistant(reply) = message
                            && matches!(reply.status, ReplyStatus::Pending | ReplyStatus::Streaming)
                            {
                                *reply = settle_reply(reply, ReplyStatus::Stopped, now, None);
                                dirty = true;
                            }
                    }
                    session = normalize_session(session);
                    let pinned = store.sessions.with(|sessions| {
                        sessions
                            .iter()
                            .find(|summary| summary.id == session.id)
                            .is_some_and(|summary| summary.pinned)
                    });
                    session.pinned = pinned;
                    store.put_session(session.clone());
                    store.session_loading.set(false);
                    store.session_error.set(false);
                    store.load_session_previews(&session);
                    if dirty {
                        store.persist_session(session);
                    }
                }
                Ok(Ok(None)) => {
                    failed_pending_focus(store);
                    store.session_loading.set(false);
                    store.session_error.set(true);
                }
                _ => {
                    failed_pending_focus(store);
                    store.session_loading.set(false);
                    store.session_error.set(true);
                }
            }
        });
    }

    pub fn rename_session(self, id: String, title: String) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        self.cancel_auto_rename(&id);
        self.title_requests.with(|requests| {
            requests.remove(&id);
        });
        let loaded = self.cache.with(|cache| cache.contains_key(&id));
        if loaded {
            let title_for_session = title.clone();
            self.update_session(&id, move |session| {
                session.title = title_for_session
            });
            self.persist_session_by_id(&id);
        } else {
            let title_for_list = title.clone();
            let id_for_list = id.clone();
            self.sessions.update(move |sessions| {
                if let Some(item) = sessions.iter_mut().find(|s| s.id == id_for_list) {
                    item.title = title_for_list;
                }
            });
            let storage = self.storage.get();
            self.spawn_task(async move {
                let _ = blocking(move || storage.rename_session(&id, &title)).await;
            });
        }
    }

    pub fn toggle_session_pin(self, id: &str) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        let Some(pinned) = self.sessions.with(|sessions| {
            sessions
                .iter()
                .find(|session| session.id == id)
                .map(|session| session.pinned)
        }) else {
            return;
        };
        self.set_session_pinned(id, !pinned);
    }

    fn set_session_pinned(self, id: &str, pinned: bool) {
        let id = id.to_owned();
        let mut changed = false;
        self.sessions.update(|sessions| {
            if let Some(session) = sessions.iter_mut().find(|session| session.id == id)
                && session.pinned != pinned {
                    session.pinned = pinned;
                    changed = true;
                }
        });
        if !changed {
            return;
        }
        self.cache.update(|cache| {
            if let Some(session) = cache.get_mut(&id) {
                session.pinned = pinned;
            }
        });
        let storage = self.storage.get();
        let store = self;
        let persist_id = id.clone();
        self.spawn_task(async move {
            let result = blocking(move || storage.set_session_pinned(&persist_id, pinned)).await;
            if matches!(result, Ok(Ok(()))) {
                return;
            }
            let mut reverted = false;
            store.sessions.update(|sessions| {
                if let Some(session) = sessions.iter_mut().find(|session| session.id == id)
                    && session.pinned == pinned {
                        session.pinned = !pinned;
                        reverted = true;
                    }
            });
            if reverted {
                store.cache.update(|cache| {
                    if let Some(session) = cache.get_mut(&id) {
                        session.pinned = !pinned;
                    }
                });
                store.toast_key("session.pin.failed");
            }
        });
    }

    pub fn clone_session(self, id: String) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        let cached = self.session_by_id_untracked(&id);
        let storage = self.storage.get();
        let clone_id = create_id();
        let store = self;
        self.spawn_task(async move {
            let source = match cached {
                Some(session) => Some(session),
                None => {
                    let load_id = id.clone();
                    let storage_for_load = storage.clone();
                    match blocking(move || storage_for_load.load_session(&load_id)).await {
                        Ok(Ok(session)) => session,
                        _ => None,
                    }
                }
            };
            let Some(source) = source else {
                store.toast_key("session.clone.failed");
                return;
            };
            let now = now_ms().max(source.updated_at.saturating_add(1));
            let cloned = clone_session(&source, clone_id.clone(), now);
            let session_for_save = cloned.clone();
            let result = blocking(move || storage.save_session(session_for_save)).await;
            match result {
                Ok(Ok(())) => {
                    store.load_session_previews(&cloned);
                    store.put_session(cloned);
                    store.select_session(clone_id);
                }
                _ => {
                    log::error!("clone session failed");
                    store.toast_key("session.clone.failed");
                }
            }
        });
    }

    // -----------------------------------------------------------------------
    // Previews
    // -----------------------------------------------------------------------

}
