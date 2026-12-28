use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread,
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use nsh_core::platform::Locale;

use crate::domain::search::{
    HistorySearchPage, SearchCloseReason, SearchDocument, SearchDocumentKind, SearchFile,
    SearchRole, build_session_documents, normalize_text, page_from_documents, query_terms,
};
use crate::domain::settings::{
    NavStyle, Settings, ThemePreference, ThinkingEffort, TtsVoice, UserLocation,
};
use crate::domain::types::{Message, Session, SessionSummary};

pub const DB_FILE_NAME: &str = "chat.sqlite3";
pub const FILES_DIR_NAME: &str = "files";
const SCHEMA_VERSION: i64 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAttachment {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub mime_type: String,
    pub is_image: bool,
    #[serde(default)]
    pub server_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.attachments.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct ImageFile {
    pub id: String,
    pub bytes: Vec<u8>,
}

type Reply<T> = SyncSender<Result<T, String>>;

enum Request {
    LoadSettings {
        default_locale: Locale,
        reply: Reply<Settings>,
    },
    SaveSettings {
        settings: Settings,
        reply: Reply<()>,
    },
    ListSessions {
        reply: Reply<Vec<SessionSummary>>,
    },
    LoadSession {
        id: String,
        reply: Reply<Option<Session>>,
    },
    SaveSession {
        session: Session,
        reply: Reply<()>,
    },
    DeleteSession {
        id: String,
        reply: Reply<()>,
    },
    RenameSession {
        id: String,
        title: String,
        reply: Reply<()>,
    },
    SetSessionPinned {
        id: String,
        pinned: bool,
        reply: Reply<()>,
    },
    LoadDrafts {
        reply: Reply<Vec<(String, Draft)>>,
    },
    SaveDraft {
        key: String,
        draft: Draft,
        reply: Reply<()>,
    },
    DeleteDraft {
        key: String,
        reply: Reply<()>,
    },
    SaveOriginal {
        id: String,
        bytes: Vec<u8>,
        reply: Reply<()>,
    },
    LoadOriginal {
        id: String,
        reply: Reply<Option<Vec<u8>>>,
    },
    DeleteOriginal {
        id: String,
        reply: Reply<()>,
    },
    ReplaceHistory {
        sessions: Vec<Session>,
        images: Vec<ImageFile>,
        progress: Option<UnboundedSender<(usize, usize)>>,
        reply: Reply<Vec<SessionSummary>>,
    },
    ExportArchive {
        sessions: Vec<Session>,
        locale: Locale,
        reply: Reply<Vec<u8>>,
    },
    ClearHistory {
        reply: Reply<()>,
    },
    Search {
        query: String,
        before_seq_id: Option<String>,
        page_size: usize,
        reply: Reply<HistorySearchPage>,
    },
}

#[derive(Clone)]
pub struct StorageHandle {
    sender: Sender<Request>,
    root: PathBuf,
}

impl StorageHandle {
    pub fn open(root: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|error| error.to_string())?;
        let db_path = root.join(DB_FILE_NAME);
        let (sender, receiver) = mpsc::channel::<Request>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let worker_root = root.clone();
        thread::Builder::new()
            .name("abyssseek-storage".to_owned())
            .spawn(move || {
                match Worker::open(&worker_root, &db_path) {
                    Ok(worker) => {
                        let _ = ready_tx.send(Ok(()));
                        worker.run(receiver);
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        ready_rx
            .recv()
            .map_err(|_| "storage worker stopped".to_owned())??;
        Ok(Self { sender, root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn file_path(&self, id: &str) -> PathBuf {
        original_path(&self.root, id)
    }

    fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Request) -> Result<T, String> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.sender
            .send(make(reply))
            .map_err(|_| "storage worker stopped".to_owned())?;
        receiver
            .recv()
            .map_err(|_| "storage worker stopped".to_owned())?
    }

    pub fn load_settings(&self, default_locale: Locale) -> Result<Settings, String> {
        self.call(|reply| Request::LoadSettings {
            default_locale,
            reply,
        })
    }

    pub fn save_settings(&self, settings: Settings) -> Result<(), String> {
        self.call(|reply| Request::SaveSettings { settings, reply })
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionSummary>, String> {
        self.call(|reply| Request::ListSessions { reply })
    }

    pub fn load_session(&self, id: &str) -> Result<Option<Session>, String> {
        self.call(|reply| Request::LoadSession {
            id: id.to_owned(),
            reply,
        })
    }

    pub fn save_session(&self, session: Session) -> Result<(), String> {
        self.call(|reply| Request::SaveSession { session, reply })
    }

    pub fn delete_session(&self, id: &str) -> Result<(), String> {
        self.call(|reply| Request::DeleteSession {
            id: id.to_owned(),
            reply,
        })
    }

    pub fn rename_session(&self, id: &str, title: &str) -> Result<(), String> {
        self.call(|reply| Request::RenameSession {
            id: id.to_owned(),
            title: title.to_owned(),
            reply,
        })
    }

    pub fn set_session_pinned(&self, id: &str, pinned: bool) -> Result<(), String> {
        self.call(|reply| Request::SetSessionPinned {
            id: id.to_owned(),
            pinned,
            reply,
        })
    }

    pub fn load_drafts(&self) -> Result<Vec<(String, Draft)>, String> {
        self.call(|reply| Request::LoadDrafts { reply })
    }

    pub fn save_draft(&self, key: &str, draft: Draft) -> Result<(), String> {
        self.call(|reply| Request::SaveDraft {
            key: key.to_owned(),
            draft,
            reply,
        })
    }

    pub fn delete_draft(&self, key: &str) -> Result<(), String> {
        self.call(|reply| Request::DeleteDraft {
            key: key.to_owned(),
            reply,
        })
    }

    pub fn save_original(&self, id: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.call(|reply| Request::SaveOriginal {
            id: id.to_owned(),
            bytes,
            reply,
        })
    }

    pub fn load_original(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        self.call(|reply| Request::LoadOriginal {
            id: id.to_owned(),
            reply,
        })
    }

    pub fn delete_original(&self, id: &str) -> Result<(), String> {
        self.call(|reply| Request::DeleteOriginal {
            id: id.to_owned(),
            reply,
        })
    }

    #[cfg(test)]
    pub fn replace_history(
        &self,
        sessions: Vec<Session>,
        images: Vec<ImageFile>,
    ) -> Result<Vec<SessionSummary>, String> {
        self.call(|reply| Request::ReplaceHistory {
            sessions,
            images,
            progress: None,
            reply,
        })
    }

    pub fn replace_history_with_progress(
        &self,
        sessions: Vec<Session>,
        images: Vec<ImageFile>,
        progress: UnboundedSender<(usize, usize)>,
    ) -> Result<Vec<SessionSummary>, String> {
        self.call(|reply| Request::ReplaceHistory {
            sessions,
            images,
            progress: Some(progress),
            reply,
        })
    }

    pub fn export_archive(&self, sessions: Vec<Session>, locale: Locale) -> Result<Vec<u8>, String> {
        self.call(|reply| Request::ExportArchive {
            sessions,
            locale,
            reply,
        })
    }

    pub fn clear_history(&self) -> Result<(), String> {
        self.call(|reply| Request::ClearHistory { reply })
    }

    pub fn search_history(
        &self,
        query: &str,
        before_seq_id: Option<&str>,
        page_size: usize,
    ) -> Result<HistorySearchPage, String> {
        self.call(|reply| Request::Search {
            query: query.to_owned(),
            before_seq_id: before_seq_id.map(str::to_owned),
            page_size,
            reply,
        })
    }
}

fn original_file_name(id: &str) -> String {
    percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn files_dir(root: &Path) -> PathBuf {
    root.join(FILES_DIR_NAME)
}

fn original_path(root: &Path, id: &str) -> PathBuf {
    files_dir(root).join(original_file_name(id))
}

struct Worker {
    conn: Connection,
    root: PathBuf,
}

impl Worker {
    fn open(root: &Path, db_path: &Path) -> Result<Self, String> {
        fs::create_dir_all(files_dir(root)).map_err(|error| error.to_string())?;
        let conn = Connection::open(db_path).map_err(|error| error.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| error.to_string())?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
            .map_err(|error| error.to_string())?;
        migrate(&conn)?;
        Ok(Self {
            conn,
            root: root.to_path_buf(),
        })
    }

    fn run(mut self, receiver: Receiver<Request>) {
        while let Ok(request) = receiver.recv() {
            match request {
                Request::LoadSettings {
                    default_locale,
                    reply,
                } => {
                    let _ = reply.send(self.load_settings(default_locale));
                }
                Request::SaveSettings { settings, reply } => {
                    let _ = reply.send(self.save_settings(&settings));
                }
                Request::ListSessions { reply } => {
                    let _ = reply.send(self.list_sessions());
                }
                Request::LoadSession { id, reply } => {
                    let _ = reply.send(self.load_session(&id));
                }
                Request::SaveSession { session, reply } => {
                    let _ = reply.send(self.save_session(&session));
                }
                Request::DeleteSession { id, reply } => {
                    let _ = reply.send(self.delete_session(&id));
                }
                Request::RenameSession { id, title, reply } => {
                    let result = self.rename_session(&id, &title);
                    let _ = reply.send(result);
                }
                Request::SetSessionPinned { id, pinned, reply } => {
                    let result = self.set_session_pinned(&id, pinned);
                    let _ = reply.send(result);
                }
                Request::LoadDrafts { reply } => {
                    let _ = reply.send(self.load_drafts());
                }
                Request::SaveDraft { key, draft, reply } => {
                    let _ = reply.send(self.save_draft(&key, &draft));
                }
                Request::DeleteDraft { key, reply } => {
                    let _ = reply.send(self.delete_draft(&key));
                }
                Request::SaveOriginal { id, bytes, reply } => {
                    let _ = reply.send(self.save_original(&id, &bytes));
                }
                Request::LoadOriginal { id, reply } => {
                    let _ = reply.send(self.load_original(&id));
                }
                Request::DeleteOriginal { id, reply } => {
                    let _ = reply.send(self.delete_original(&id));
                }
                Request::ReplaceHistory {
                    sessions,
                    images,
                    progress,
                    reply,
                } => {
                    let _ = reply.send(self.replace_history(&sessions, &images, progress.as_ref()));
                }
                Request::ExportArchive {
                    sessions,
                    locale,
                    reply,
                } => {
                    let _ = reply.send(self.export_archive(&sessions, locale));
                }
                Request::ClearHistory { reply } => {
                    let _ = reply.send(self.replace_history(&[], &[], None).map(|_| ()));
                }
                Request::Search {
                    query,
                    before_seq_id,
                    page_size,
                    reply,
                } => {
                    let _ = reply.send(self.search_history(
                        &query,
                        before_seq_id.as_deref(),
                        page_size,
                    ));
                }
            }
        }
    }

    fn rename_session(&self, id: &str, title: &str) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        tx.execute(
            "UPDATE sessions SET title = ?2 WHERE id = ?1",
            params![id, title],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "UPDATE search_documents SET title = ?2, title_text = ?3 WHERE session_id = ?1",
            params![id, title, normalize_text(title)],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn set_session_pinned(&self, id: &str, pinned: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE sessions SET pinned = ?2 WHERE id = ?1",
                params![id, pinned as i64],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn search_history(
        &self,
        query: &str,
        before_seq_id: Option<&str>,
        page_size: usize,
    ) -> Result<HistorySearchPage, String> {
        let invalid = || HistorySearchPage {
            queried_seq_id: "0".to_owned(),
            close_reason: SearchCloseReason::InvalidQuery,
            ..HistorySearchPage::default()
        };
        let Some(terms) = query_terms(query) else {
            return Ok(invalid());
        };
        if page_size == 0 {
            return Ok(invalid());
        }
        let mut parameters: Vec<rusqlite::types::Value> = Vec::new();
        let mut all_in = |column: &str| -> String {
            terms
                .iter()
                .map(|term| {
                    parameters.push(rusqlite::types::Value::Text(term.clone()));
                    format!("instr({column}, ?{}) > 0", parameters.len())
                })
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        let title_matches = all_in("title_text");
        let content_matches = all_in("content_text");
        let condition = format!(
            "((kind = 'title' AND {title_matches}) OR \
             (kind = 'message' AND {content_matches}))"
        );
        let term_parameters = parameters.len();
        let total: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM search_documents WHERE {condition}"),
                rusqlite::params_from_iter(parameters.iter()),
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        let total = total.max(0) as usize;
        if total == 0 {
            return Ok(HistorySearchPage {
                close_reason: SearchCloseReason::Success,
                queried_seq_id: "0".to_owned(),
                has_more: false,
                items: Vec::new(),
            });
        }
        let start = match before_seq_id {
            None | Some("") => 0,
            Some(value) => match value.parse::<u64>() {
                Ok(0) => total,
                Ok(cursor) if cursor as usize > total => 0,
                Ok(cursor) => total - cursor as usize + 1,
                Err(_) => return Ok(invalid()),
            },
        };
        if start >= total {
            return Ok(HistorySearchPage {
                close_reason: SearchCloseReason::Success,
                queried_seq_id: "0".to_owned(),
                has_more: false,
                items: Vec::new(),
            });
        }
        let limit_index = term_parameters + 1;
        let offset_index = term_parameters + 2;
        parameters.push(rusqlite::types::Value::Integer(
            page_size.min(i64::MAX as usize) as i64,
        ));
        parameters.push(rusqlite::types::Value::Integer(start.min(i64::MAX as usize) as i64));
        let sql = format!(
            "SELECT key, session_id, message_id, kind, role, parent_message_id, timestamp, \
             model_type, title, content, files_json, branch_index, total_branches \
             FROM search_documents WHERE {condition} \
             ORDER BY timestamp DESC, key ASC LIMIT ?{limit_index} OFFSET ?{offset_index}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, i64>(11)?,
                    row.get::<_, i64>(12)?,
                ))
            })
            .map_err(|error| error.to_string())?;
        let mut documents = Vec::new();
        for row in rows {
            let (
                key,
                session_id,
                message_id,
                kind,
                role,
                parent_message_id,
                timestamp,
                model_type,
                title,
                content,
                files_json,
                branch_index,
                total_branches,
            ) = row.map_err(|error| error.to_string())?;
            let Some(kind) = SearchDocumentKind::parse(&kind) else {
                continue;
            };
            let files: Vec<SearchFile> = serde_json::from_str(&files_json).unwrap_or_default();
            documents.push(SearchDocument {
                key,
                session_id,
                message_id,
                kind,
                role: role.as_deref().and_then(SearchRole::parse),
                parent_message_id,
                timestamp,
                model_type,
                title,
                content,
                files,
                branch_index: branch_index.max(0) as u32,
                total_branches: total_branches.max(0) as u32,
            });
        }
        Ok(page_from_documents(&documents, query, total, start))
    }
    

    fn load_settings(&self, default_locale: Locale) -> Result<Settings, String> {
        let mut settings = Settings::defaults(default_locale);
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM settings")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|error| error.to_string())?;
        for row in rows {
            let (key, value) = row.map_err(|error| error.to_string())?;
            match key.as_str() {
                "api_origin" => {
                    if let Ok(origin) = crate::domain::settings::normalize_api_origin(&value) {
                        settings.api_origin = origin;
                    }
                }
                "api_key" => {
                    settings.api_key = (!value.is_empty()).then_some(value);
                }
                "locale" => {
                    if let Some(locale) = Locale::parse(&value) {
                        settings.locale = locale;
                    }
                }
                "theme_preference" => {
                    if let Some(pref) = ThemePreference::parse(&value) {
                        settings.theme_preference = pref;
                    }
                }
                "nav_style" => {
                    if let Some(style) = NavStyle::parse(&value) {
                        settings.nav_style = style;
                    }
                }
                "ui_font" => {
                    settings.ui_font =
                        crate::domain::settings::normalize_font_family(&value).ok().flatten();
                }
                "code_font" => {
                    settings.code_font =
                        crate::domain::settings::normalize_font_family(&value).ok().flatten();
                }
                "font_size" => {
                    if value == "system" {
                        settings.font_size = None;
                    } else if let Ok(index) = value.parse::<usize>() {
                        settings.font_size = Some(
                            crate::domain::settings::clamp_font_size_index(index) as u8,
                        );
                    }
                }
                "location" => {
                    settings.location = serde_json::from_str::<UserLocation>(&value)
                        .ok()
                        .and_then(UserLocation::normalize);
                }
                "tts_voice" => {
                    if let Some(voice) = TtsVoice::parse(&value) {
                        settings.tts_voice = voice;
                    }
                }
                "thinking" => settings.thinking = value == "true",
                "thinking_effort" => {
                    if let Some(effort) = ThinkingEffort::parse(&value) {
                        settings.thinking_effort = effort;
                    }
                }
                "search" => settings.search = value == "true",
                "sider_collapsed" => settings.sider_collapsed = value == "true",
                _ => {}
            }
        }
        Ok(settings)
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let pairs: Vec<(&str, String)> = vec![
            ("api_origin", settings.api_origin.clone()),
            ("api_key", settings.api_key.clone().unwrap_or_default()),
            ("locale", settings.locale.as_str().to_owned()),
            (
                "theme_preference",
                settings.theme_preference.as_str().to_owned(),
            ),
            ("nav_style", settings.nav_style.as_str().to_owned()),
            ("ui_font", settings.ui_font.clone().unwrap_or_default()),
            (
                "code_font",
                settings.code_font.clone().unwrap_or_default(),
            ),
            (
                "font_size",
                settings
                    .font_size_index()
                    .map(|index| index.to_string())
                    .unwrap_or_else(|| "system".to_owned()),
            ),
            (
                "location",
                settings
                    .location
                    .as_ref()
                    .map(|location| serde_json::to_string(location).unwrap_or_default())
                    .unwrap_or_default(),
            ),
            ("tts_voice", settings.tts_voice.as_str().to_owned()),
            ("thinking", settings.thinking.to_string()),
            ("thinking_effort", settings.thinking_effort.as_str().to_owned()),
            ("search", settings.search.to_string()),
            ("sider_collapsed", settings.sider_collapsed.to_string()),
        ];
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .map_err(|error| error.to_string())?;
        for (key, value) in pairs {
            stmt.execute(params![key, value])
                .map_err(|error| error.to_string())?;
        }
        drop(stmt);
        tx.commit().map_err(|error| error.to_string())
    }

    fn list_sessions(&self) -> Result<Vec<SessionSummary>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, created_at, updated_at, pinned FROM sessions ORDER BY updated_at DESC",
            )
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SessionSummary {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    created_at: row.get(2)?,
                    updated_at: row.get(3)?,
                    pinned: row.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    fn load_session(&self, id: &str) -> Result<Option<Session>, String> {
        let summary = self
            .conn
            .query_row(
                "SELECT title, created_at, updated_at, root_message_id, pinned FROM sessions WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, i64>(4)? != 0,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((title, created_at, updated_at, root_message_id, pinned)) = summary else {
            return Ok(None);
        };
        let mut stmt = self
            .conn
            .prepare("SELECT payload FROM messages WHERE session_id = ?1 ORDER BY ordinal ASC")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map(params![id], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        let mut messages = Vec::new();
        for row in rows {
            let payload = row.map_err(|error| error.to_string())?;
            let message: Message = serde_json::from_str(&payload).map_err(|error| error.to_string())?;
            messages.push(message);
        }
        Ok(Some(Session {
            id: id.to_owned(),
            title,
            created_at,
            updated_at,
            messages,
            root_message_id,
            pinned,
        }))
    }

    fn save_session(&self, session: &Session) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id, pinned)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, updated_at = excluded.updated_at,
               root_message_id = excluded.root_message_id",
            params![
                session.id,
                session.title,
                session.created_at,
                session.updated_at,
                session.root_message_id,
                session.pinned as i64
            ],
        )
        .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM messages WHERE session_id = ?1", params![session.id])
            .map_err(|error| error.to_string())?;
        tx.execute(
            "DELETE FROM attachment_refs WHERE session_id = ?1",
            params![session.id],
        )
        .map_err(|error| error.to_string())?;
        {
            let mut statements = SessionStatements::prepare(&tx)?;
            statements.insert_session(session)?;
        }
        replace_session_search_documents(&tx, session)?;
        tx.commit().map_err(|error| error.to_string())
    }

    fn delete_session(&self, id: &str) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        tx.execute(
            "DELETE FROM attachment_refs WHERE session_id = ?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM sessions WHERE id = ?1", params![id])
            .map_err(|error| error.to_string())?;
        tx.execute(
            "DELETE FROM search_documents WHERE session_id = ?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        self.cleanup_orphans()
    }

    fn cleanup_orphans(&self) -> Result<(), String> {
        let referenced = referenced_file_ids(&self.conn)?;
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM attachments")
            .map_err(|error| error.to_string())?;
        let ids: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        drop(stmt);
        let orphans: Vec<String> = ids
            .into_iter()
            .filter(|id| !referenced.contains(id))
            .collect();
        if orphans.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        {
            let mut del = tx
                .prepare_cached("DELETE FROM attachments WHERE id = ?1")
                .map_err(|error| error.to_string())?;
            for id in &orphans {
                del.execute(params![id])
                    .map_err(|error| error.to_string())?;
            }
        }
        tx.commit().map_err(|error| error.to_string())?;
        for id in orphans {
            let path = original_path(&self.root, &id);
            if path.exists() {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn load_drafts(&self) -> Result<Vec<(String, Draft)>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT session_key, text, attachments_json FROM drafts")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| error.to_string())?;
        let mut drafts = Vec::new();
        for row in rows {
            let (key, text, attachments_json) = row.map_err(|error| error.to_string())?;
            let attachments: Vec<DraftAttachment> =
                serde_json::from_str(&attachments_json).unwrap_or_default();
            drafts.push((
                key,
                Draft {
                    text,
                    attachments,
                },
            ));
        }
        Ok(drafts)
    }

    fn save_draft(&self, key: &str, draft: &Draft) -> Result<(), String> {
        if draft.is_empty() {
            return self.delete_draft(key);
        }
        let attachments = serde_json::to_string(&draft.attachments).map_err(|error| error.to_string())?;
        self.conn
            .execute(
                "INSERT INTO drafts(session_key, text, attachments_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(session_key) DO UPDATE SET text = excluded.text, attachments_json = excluded.attachments_json",
                params![key, draft.text, attachments],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn delete_draft(&self, key: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM drafts WHERE session_key = ?1", params![key])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn save_original(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        let path = original_path(&self.root, id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temp = path.with_extension("tmp");
        fs::write(&temp, bytes).map_err(|error| error.to_string())?;
        fs::rename(&temp, &path).map_err(|error| error.to_string())
    }

    fn load_original(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let path = original_path(&self.root, id);
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn delete_original(&self, id: &str) -> Result<(), String> {
        let path = original_path(&self.root, id);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn replace_history(
        &mut self,
        sessions: &[Session],
        images: &[ImageFile],
        progress: Option<&UnboundedSender<(usize, usize)>>,
    ) -> Result<Vec<SessionSummary>, String> {
        let files_dir = files_dir(&self.root);
        let staging = self.root.join("files_staging");
        let backup = self.root.join("files_old");
        if staging.exists() {
            fs::remove_dir_all(&staging).map_err(|error| error.to_string())?;
        }
        if backup.exists() {
            fs::remove_dir_all(&backup).map_err(|error| error.to_string())?;
        }
        fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
        for image in images {
            fs::write(staging.join(original_file_name(&image.id)), &image.bytes)
                .map_err(|error| error.to_string())?;
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let result = (|| -> Result<Vec<SessionSummary>, String> {
            tx.execute("DELETE FROM messages", [])
                .map_err(|error| error.to_string())?;
            tx.execute("DELETE FROM attachment_refs", [])
                .map_err(|error| error.to_string())?;
            tx.execute("DELETE FROM attachments", [])
                .map_err(|error| error.to_string())?;
            tx.execute("DELETE FROM sessions", [])
                .map_err(|error| error.to_string())?;
            tx.execute("DELETE FROM search_documents", [])
                .map_err(|error| error.to_string())?;
            tx.execute("DELETE FROM drafts", [])
                .map_err(|error| error.to_string())?;
            let mut session_stmt = tx
                .prepare_cached(
                    "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id, pinned)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|error| error.to_string())?;
            let mut statements = SessionStatements::prepare(&tx)?;
            let mut summaries = Vec::with_capacity(sessions.len());
            for session in sessions {
                session_stmt
                    .execute(params![
                        session.id,
                        session.title,
                        session.created_at,
                        session.updated_at,
                        session.root_message_id,
                        session.pinned as i64
                    ])
                    .map_err(|error| error.to_string())?;
                statements.insert_session(session)?;
                insert_session_search_documents(&tx, session)?;
                summaries.push(session.summary());
                if let Some(progress) = progress {
                    let _ = progress.send((summaries.len(), sessions.len()));
                }
            }
            drop(statements);
            drop(session_stmt);
            summaries.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            Ok(summaries)
        })();
        if let Err(error) = result {
            let _ = tx.rollback();
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
        // Swap the originals directory before committing; roll back both if commit fails.
        if files_dir.exists() {
            fs::rename(&files_dir, &backup)
                .map_err(|error| format!("move originals aside: {error}"))?;
        }
        if let Err(error) = fs::rename(&staging, &files_dir) {
            if backup.exists() {
                let _ = fs::rename(&backup, &files_dir);
            }
            let _ = tx.rollback();
            return Err(format!("install staged originals: {error}"));
        }
        if let Err(error) = tx.commit() {
            let _ = fs::remove_dir_all(&files_dir);
            if backup.exists() {
                let _ = fs::rename(&backup, &files_dir);
            }
            return Err(format!("commit history replacement: {error}"));
        }
        if backup.exists() {
            let _ = fs::remove_dir_all(&backup);
        }
        result
    }

    fn export_archive(&self, sessions: &[Session], locale: Locale) -> Result<Vec<u8>, String> {
        let mut load = |id: &str| -> Option<Vec<u8>> { self.load_original(id).ok().flatten() };
        crate::storage::archive::write_archive(sessions, locale, &mut load)
            .map_err(|error| format!("{error:?}"))
    }
}

fn replace_session_search_documents(conn: &Connection, session: &Session) -> Result<(), String> {
    conn.execute(
        "DELETE FROM search_documents WHERE session_id = ?1",
        params![session.id],
    )
    .map_err(|error| error.to_string())?;
    insert_session_search_documents(conn, session)
}

fn insert_session_search_documents(conn: &Connection, session: &Session) -> Result<(), String> {
    let mut stmt = conn
        .prepare_cached(
            "INSERT OR REPLACE INTO search_documents(
               key, session_id, message_id, kind, role, parent_message_id, timestamp,
               model_type, title, content, thinking, files_json, branch_index, total_branches,
               title_text, content_text, thinking_text
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        )
        .map_err(|error| error.to_string())?;
    for document in build_session_documents(session) {
        let files_json =
            serde_json::to_string(&document.files).map_err(|error| error.to_string())?;
        stmt.execute(params![
            document.key,
            document.session_id,
            document.message_id,
            document.kind.as_str(),
            document.role.map(SearchRole::as_str),
            document.parent_message_id,
            document.timestamp,
            document.model_type,
            document.title,
            document.content,
            "",
            files_json,
            document.branch_index as i64,
            document.total_branches as i64,
            normalize_text(&document.title),
            normalize_text(&document.content),
            "",
        ])
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn reindex_existing_search_documents(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM search_documents", [])
        .map_err(|error| error.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, title, created_at, updated_at, root_message_id FROM sessions")
        .map_err(|error| error.to_string())?;
    let sessions: Vec<(String, String, i64, i64, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let mut message_stmt = conn
        .prepare_cached("SELECT payload FROM messages WHERE session_id = ?1 ORDER BY ordinal ASC")
        .map_err(|error| error.to_string())?;
    for (id, title, created_at, updated_at, root_message_id) in sessions {
        let payloads: Vec<String> = message_stmt
            .query_map(params![id], |row| row.get(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let mut messages = Vec::with_capacity(payloads.len());
        for payload in payloads {
            let message: Message =
                serde_json::from_str(&payload).map_err(|error| error.to_string())?;
            messages.push(message);
        }
        let session = Session {
            id,
            title,
            created_at,
            updated_at,
            messages,
            root_message_id,
            pinned: false,
        };
        insert_session_search_documents(conn, &session)?;
    }
    Ok(())
}

const INSERT_MESSAGE_SQL: &str =
    "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
const INSERT_ATTACHMENT_REF_SQL: &str =
    "INSERT OR IGNORE INTO attachment_refs(session_id, file_id) VALUES (?1, ?2)";
const UPSERT_ATTACHMENT_SQL: &str =
    "INSERT INTO attachments(id, name, mime_type, size, is_image, file_name)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
     ON CONFLICT(id) DO UPDATE SET name = excluded.name, mime_type = excluded.mime_type,
       size = excluded.size, is_image = excluded.is_image";

struct SessionStatements<'conn> {
    messages: rusqlite::CachedStatement<'conn>,
    attachment_refs: rusqlite::CachedStatement<'conn>,
    attachments: rusqlite::CachedStatement<'conn>,
}

impl<'conn> SessionStatements<'conn> {
    fn prepare(conn: &'conn Connection) -> Result<Self, String> {
        Ok(Self {
            messages: conn
                .prepare_cached(INSERT_MESSAGE_SQL)
                .map_err(|error| error.to_string())?,
            attachment_refs: conn
                .prepare_cached(INSERT_ATTACHMENT_REF_SQL)
                .map_err(|error| error.to_string())?,
            attachments: conn
                .prepare_cached(UPSERT_ATTACHMENT_SQL)
                .map_err(|error| error.to_string())?,
        })
    }

    fn insert_session(&mut self, session: &Session) -> Result<(), String> {
        for (ordinal, message) in session.messages.iter().enumerate() {
            let payload = serde_json::to_string(message).map_err(|error| error.to_string())?;
            self.messages
                .execute(params![
                    session.id,
                    message.id(),
                    ordinal as i64,
                    message.parent_id(),
                    message.selected_child_id(),
                    match message.role() {
                        crate::domain::types::Role::User => "user",
                        crate::domain::types::Role::Assistant => "assistant",
                    },
                    message.created_at(),
                    payload
                ])
                .map_err(|error| error.to_string())?;
            if let Message::User(user) = message {
                for file in &user.files {
                    self.attachments
                        .execute(params![
                            file.id,
                            file.name,
                            file.mime_type,
                            file.size as i64,
                            file.is_image as i64,
                            original_file_name(&file.id)
                        ])
                        .map_err(|error| error.to_string())?;
                    self.attachment_refs
                        .execute(params![session.id, file.id])
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(())
    }
}

fn referenced_file_ids(conn: &Connection) -> Result<HashSet<String>, String> {
    let mut referenced = HashSet::new();
    let mut stmt = conn
        .prepare("SELECT file_id FROM attachment_refs")
        .map_err(|error| error.to_string())?;
    for row in stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
    {
        referenced.insert(row.map_err(|error| error.to_string())?);
    }
    let mut stmt = conn
        .prepare("SELECT attachments_json FROM drafts")
        .map_err(|error| error.to_string())?;
    for row in stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
    {
        let json = row.map_err(|error| error.to_string())?;
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&json) {
            for item in items {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    referenced.insert(id.to_owned());
                }
            }
        }
    }
    Ok(referenced)
}

fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )
    .map_err(|error| error.to_string())?;
    let mut version: i64 = conn
        .query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    if version > SCHEMA_VERSION {
        return Err(format!(
            "database schema version {version} is newer than this app supports ({SCHEMA_VERSION})"
        ));
    }
    while version < SCHEMA_VERSION {
        version += 1;
        let tx = conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        match version {
            1 => {
                tx.execute_batch(
                    "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                     CREATE TABLE sessions (
                       id TEXT PRIMARY KEY,
                       title TEXT NOT NULL,
                       created_at INTEGER NOT NULL,
                       updated_at INTEGER NOT NULL,
                       root_message_id TEXT
                     );
                     CREATE INDEX sessions_updated_at ON sessions(updated_at DESC);
                     CREATE TABLE messages (
                       session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                       id TEXT NOT NULL,
                       ordinal INTEGER NOT NULL,
                       parent_id TEXT,
                       selected_child_id TEXT,
                       role TEXT NOT NULL,
                       created_at INTEGER NOT NULL,
                       payload TEXT NOT NULL,
                       PRIMARY KEY (session_id, id)
                     );
                     CREATE INDEX messages_order ON messages(session_id, ordinal);
                     CREATE TABLE attachments (
                       id TEXT PRIMARY KEY,
                       name TEXT NOT NULL,
                       mime_type TEXT NOT NULL,
                       size INTEGER NOT NULL,
                       is_image INTEGER NOT NULL,
                       file_name TEXT NOT NULL
                     );
                     CREATE TABLE attachment_refs (
                       session_id TEXT NOT NULL,
                       file_id TEXT NOT NULL,
                       PRIMARY KEY (session_id, file_id)
                     );
                     CREATE TABLE drafts (
                       session_key TEXT PRIMARY KEY,
                       text TEXT NOT NULL,
                       attachments_json TEXT NOT NULL
                     );",
                )
                .map_err(|error| error.to_string())?;
            }
            2 => {
                tx.execute_batch(
                    "CREATE TABLE search_documents (
                       key TEXT PRIMARY KEY,
                       session_id TEXT NOT NULL,
                       message_id TEXT,
                       kind TEXT NOT NULL,
                       role TEXT,
                       parent_message_id TEXT,
                       timestamp INTEGER NOT NULL,
                       model_type TEXT,
                       title TEXT NOT NULL,
                       content TEXT NOT NULL,
                       thinking TEXT NOT NULL,
                       files_json TEXT NOT NULL,
                       branch_index INTEGER NOT NULL,
                       total_branches INTEGER NOT NULL,
                       title_text TEXT NOT NULL,
                       content_text TEXT NOT NULL,
                       thinking_text TEXT NOT NULL
                     );
                     CREATE INDEX search_documents_timestamp
                       ON search_documents(timestamp DESC, key);
                     CREATE INDEX search_documents_session
                       ON search_documents(session_id);",
                )
                .map_err(|error| error.to_string())?;
                reindex_existing_search_documents(&tx)?;
            }
            3 => {
                tx.execute_batch(
                    "ALTER TABLE sessions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
                )
                .map_err(|error| error.to_string())?;
            }
            _ => return Err("missing migration".to_owned()),
        }
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![version.to_string()],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{
        AssistantMessage, FileAttachment, ReplyStatus, UserMessage, create_id, now_ms,
    };

    fn sample_session() -> Session {
        let mut session = Session::new("s1", 100);
        session.title = "测试".into();
        session.messages.push(Message::User(UserMessage {
            id: "u1".into(),
            created_at: 101,
            content: "hello".into(),
            files: vec![FileAttachment {
                id: "f1".into(),
                server_id: Some("srv".into()),
                image_size_checked: false,
                name: "a.txt".into(),
                size: 5,
                is_image: false,
                mime_type: "text/plain".into(),
            }],
            parent_id: None,
            selected_child_id: Some("a1".into()),
        }));
        session.messages.push(Message::Assistant(AssistantMessage {
            id: "a1".into(),
            created_at: 102,
            parent_id: Some("u1".into()),
            status: ReplyStatus::Done,
            ..Default::default()
        }));
        session.root_message_id = Some("u1".into());
        session
    }

    #[test]
    fn persists_settings_sessions_drafts_and_originals() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        let mut settings = Settings::defaults(Locale::EN_US);
        settings.api_origin = "http://localhost:8080".into();
        settings.api_key = Some("secret".into());
        settings.thinking = true;
        settings.thinking_effort = ThinkingEffort::Max;
        settings.nav_style = NavStyle::Tree;
        settings.ui_font = Some("Segoe UI, sans-serif".into());
        settings.code_font = Some("Consolas, monospace".into());
        settings.font_size = Some(5);
        storage.save_settings(settings.clone()).unwrap();
        assert_eq!(storage.load_settings(crate::domain::settings::zh_cn()).unwrap(), settings);

        let session = sample_session();
        storage.save_session(session.clone()).unwrap();
        assert_eq!(storage.load_session("s1").unwrap(), Some(session));
        assert_eq!(storage.list_sessions().unwrap().len(), 1);

        storage
            .save_original("f1", b"hello".to_vec())
            .unwrap();
        assert_eq!(
            storage.load_original("f1").unwrap(),
            Some(b"hello".to_vec())
        );

        let draft = Draft {
            text: "草稿".into(),
            attachments: vec![DraftAttachment {
                id: "d1".into(),
                name: "x.png".into(),
                size: 10,
                mime_type: "image/png".into(),
                is_image: true,
                server_id: None,
            }],
        };
        storage.save_draft("", draft.clone()).unwrap();
        assert_eq!(storage.load_drafts().unwrap(), vec![("".to_owned(), draft)]);

        storage.delete_session("s1").unwrap();
        assert_eq!(storage.load_session("s1").unwrap(), None);
        assert_eq!(storage.load_original("f1").unwrap(), None);
    }

    #[test]
    fn persists_session_pin_state() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        let mut session = sample_session();
        storage.save_session(session.clone()).unwrap();
        assert!(!storage.list_sessions().unwrap()[0].pinned);

        storage.set_session_pinned("s1", true).unwrap();
        assert!(storage.list_sessions().unwrap()[0].pinned);
        session.pinned = true;
        assert_eq!(storage.load_session("s1").unwrap(), Some(session.clone()));

        // A stale full-session save must not overwrite the pin flag.
        let mut stale = session.clone();
        stale.pinned = false;
        stale.title = "renamed".into();
        storage.save_session(stale).unwrap();
        assert!(storage.load_session("s1").unwrap().unwrap().pinned);
        assert!(storage.list_sessions().unwrap()[0].pinned);

        storage.replace_history(vec![session], Vec::new()).unwrap();
        assert!(storage.load_session("s1").unwrap().unwrap().pinned);
        storage.clear_history().unwrap();
        assert!(storage.list_sessions().unwrap().is_empty());
    }

    #[test]
    fn full_text_index_tracks_saves_renames_deletes_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        let mut session = sample_session();
        session.title = "Alpha title".into();
        storage.save_session(session.clone()).unwrap();

        let page = storage.search_history("hello", None, 20).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].message_id.as_deref(), Some("u1"));
        assert!(storage.search_history("alpha", None, 20).unwrap().items.iter().any(|item| item.is_title));

        storage.rename_session("s1", "hello title").unwrap();
        let title_page = storage.search_history("hello", None, 20).unwrap();
        assert_eq!(title_page.items.len(), 2);
        let title_item = title_page.items.iter().find(|item| item.is_title).unwrap();
        assert_eq!(title_item.title_plain(), "hello title");

        session.messages[0] = Message::User(UserMessage {
            id: "u1".into(),
            created_at: 101,
            content: "changed body".into(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: Some("a1".into()),
        });
        session.updated_at = 200;
        storage.save_session(session.clone()).unwrap();
        assert!(storage.search_history("hello", None, 20).unwrap().items.iter().all(|item| item.is_title));
        assert_eq!(storage.search_history("changed", None, 20).unwrap().items.len(), 1);

        storage.delete_session("s1").unwrap();
        assert!(storage.search_history("changed", None, 20).unwrap().items.is_empty());

        let mut replaced = Session::new("s2", 500);
        replaced.title = "Replacement".into();
        replaced.messages.push(sample_session().messages[0].clone());
        storage
            .replace_history(vec![replaced], Vec::new())
            .unwrap();
        let page = storage.search_history("hello", None, 20).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].session_id, "s2");
        storage.clear_history().unwrap();
        assert!(storage.search_history("hello", None, 20).unwrap().items.is_empty());
    }

    #[test]
    fn failed_history_replacement_keeps_existing_data() {
        let dir = tempfile::tempdir().unwrap();
        let old = sample_session();
        let old_draft = Draft {
            text: "draft".into(),
            attachments: Vec::new(),
        };
        {
            let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
            storage.save_session(old.clone()).unwrap();
            storage.save_original("f1", b"hello".to_vec()).unwrap();
            storage.save_draft("", old_draft.clone()).unwrap();

            let first = Session::new("dup", 300);
            let second = Session::new("dup", 301);
            let result = storage.replace_history(
                vec![first, second],
                vec![ImageFile {
                    id: "new_img".into(),
                    bytes: vec![9, 8, 7],
                }],
            );
            assert!(result.is_err());
        }

        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(storage.load_session("s1").unwrap(), Some(old));
        assert_eq!(storage.load_session("dup").unwrap(), None);
        assert_eq!(storage.load_original("f1").unwrap(), Some(b"hello".to_vec()));
        assert_eq!(storage.load_original("new_img").unwrap(), None);
        assert_eq!(storage.load_drafts().unwrap(), vec![(String::new(), old_draft)]);
        assert_eq!(storage.search_history("hello", None, 20).unwrap().items.len(), 1);
        assert!(storage.search_history("First", None, 20).unwrap().items.is_empty());
        drop(storage);

        let conn = rusqlite::Connection::open(dir.path().join(DB_FILE_NAME)).unwrap();
        let refs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM attachment_refs WHERE session_id = 's1' AND file_id = 'f1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(refs, 1);
        let new_attachments: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM attachments WHERE id = 'new_img'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(new_attachments, 0);
    }

    #[test]
    fn save_and_replace_store_the_same_session() {
        let saved_dir = tempfile::tempdir().unwrap();
        let replaced_dir = tempfile::tempdir().unwrap();
        let mut session = sample_session();
        session.updated_at = 200;
        session = crate::domain::branches::append_branch(
            session,
            Some("u1"),
            vec![Message::Assistant(AssistantMessage {
                id: "a2".into(),
                created_at: 103,
                status: ReplyStatus::Done,
                ..Default::default()
            })],
        );
        {
            let saved = StorageHandle::open(saved_dir.path().to_path_buf()).unwrap();
            saved.save_session(session.clone()).unwrap();
            let expected = saved.search_history("hello", None, 20).unwrap();
            let replaced = StorageHandle::open(replaced_dir.path().to_path_buf()).unwrap();
            replaced
                .replace_history(vec![session.clone()], Vec::new())
                .unwrap();
            assert_eq!(saved.load_session("s1").unwrap(), Some(session.clone()));
            assert_eq!(replaced.load_session("s1").unwrap(), Some(session));
            assert_eq!(replaced.search_history("hello", None, 20).unwrap(), expected);
            assert_eq!(saved.list_sessions().unwrap(), replaced.list_sessions().unwrap());
        }
        let dump = |path: &std::path::Path, select: &str| -> Vec<Vec<rusqlite::types::Value>> {
            let conn = Connection::open(path).unwrap();
            let mut stmt = conn.prepare(select).unwrap();
            let columns = stmt.column_count();
            stmt.query_map([], |row| {
                let mut values = Vec::with_capacity(columns);
                for index in 0..columns {
                    values.push(row.get::<_, rusqlite::types::Value>(index).unwrap());
                }
                Ok(values)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
        };
        for select in [
            "SELECT id, title, created_at, updated_at, root_message_id FROM sessions ORDER BY id",
            "SELECT session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload FROM messages ORDER BY session_id, ordinal",
            "SELECT id, name, mime_type, size, is_image, file_name FROM attachments ORDER BY id",
            "SELECT session_id, file_id FROM attachment_refs ORDER BY session_id, file_id",
            "SELECT key, session_id, message_id, kind, role, parent_message_id, timestamp, model_type, title, content, thinking, files_json, branch_index, total_branches FROM search_documents ORDER BY key",
        ] {
            assert_eq!(
                dump(&saved_dir.path().join(DB_FILE_NAME), select),
                dump(&replaced_dir.path().join(DB_FILE_NAME), select),
                "{select}"
            );
        }
    }

    #[test]
    fn replaces_history_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        storage.save_session(sample_session()).unwrap();
        let replaced = Session::new(create_id(), now_ms());
        let images = vec![ImageFile {
            id: "img1".into(),
            bytes: vec![1, 2, 3],
        }];
        let summaries = storage
            .replace_history(vec![replaced.clone()], images)
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(storage.load_session(&replaced.id).unwrap(), Some(replaced));
        assert_eq!(storage.load_original("img1").unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(storage.load_session("s1").unwrap(), None);
    }

    #[test]
    fn rejects_database_from_newer_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join(DB_FILE_NAME)).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta(key, value) VALUES ('schema_version', '99');",
        )
        .unwrap();
        drop(conn);
        let error = StorageHandle::open(dir.path().to_path_buf())
            .err()
            .expect("newer schema is rejected");
        assert!(error.contains("newer"), "{error}");
    }

    #[test]
    fn migrates_version_one_database_and_reindexes_history() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join(DB_FILE_NAME)).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE sessions (
               id TEXT PRIMARY KEY,
               title TEXT NOT NULL,
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL,
               root_message_id TEXT
             );
             CREATE INDEX sessions_updated_at ON sessions(updated_at DESC);
             CREATE TABLE messages (
               session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
               id TEXT NOT NULL,
               ordinal INTEGER NOT NULL,
               parent_id TEXT,
               selected_child_id TEXT,
               role TEXT NOT NULL,
               created_at INTEGER NOT NULL,
               payload TEXT NOT NULL,
               PRIMARY KEY (session_id, id)
             );
             CREATE INDEX messages_order ON messages(session_id, ordinal);
             CREATE TABLE attachments (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL,
               mime_type TEXT NOT NULL,
               size INTEGER NOT NULL,
               is_image INTEGER NOT NULL,
               file_name TEXT NOT NULL
             );
             CREATE TABLE attachment_refs (
               session_id TEXT NOT NULL,
               file_id TEXT NOT NULL,
               PRIMARY KEY (session_id, file_id)
             );
             CREATE TABLE drafts (
               session_key TEXT PRIMARY KEY,
               text TEXT NOT NULL,
               attachments_json TEXT NOT NULL
             );
             INSERT INTO meta(key, value) VALUES ('schema_version', '1');
             INSERT INTO sessions(id, title, created_at, updated_at, root_message_id)
               VALUES ('s1', 'Rust Notes', 10, 20, 'u1');",
        )
        .unwrap();
        let user_payload = serde_json::json!({
            "role": "user",
            "id": "u1",
            "created_at": 11,
            "content": "Find document text",
            "files": [],
            "parent_id": null,
            "selected_child_id": "a1"
        });
        let assistant_payload = serde_json::json!({
            "role": "assistant",
            "id": "a1",
            "created_at": 12,
            "status": "done",
            "blocks": [{
                "type": "text",
                "text": "document answer",
                "citations": [],
                "is_template": false
            }],
            "parent_id": "u1",
            "selected_child_id": null
        });
        conn.execute(
            "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params!["s1", "u1", 0, Option::<String>::None, Some("a1"), "user", 11, user_payload.to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params!["s1", "a1", 1, Some("u1"), Option::<String>::None, "assistant", 12, assistant_payload.to_string()],
        )
        .unwrap();
        drop(conn);

        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        let sessions = storage.list_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Rust Notes");
        assert!(!sessions[0].pinned);
        let session = storage.load_session("s1").unwrap().unwrap();
        assert_eq!(session.messages.len(), 2);
        let page = storage.search_history("document", None, 20).unwrap();
        assert!(!page.items.is_empty());
        storage.set_session_pinned("s1", true).unwrap();
        assert!(storage.list_sessions().unwrap()[0].pinned);
        drop(storage);

        let conn = Connection::open(dir.path().join(DB_FILE_NAME)).unwrap();
        let version: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION.to_string());
    }

    #[test]
    fn saves_overwrites_and_clears_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        assert!(storage.load_drafts().unwrap().is_empty());

        let draft = Draft {
            text: "hello".into(),
            attachments: vec![DraftAttachment {
                id: "d1".into(),
                name: "a.txt".into(),
                size: 4,
                mime_type: "text/plain".into(),
                is_image: false,
                server_id: Some("srv".into()),
            }],
        };
        storage.save_draft("", draft.clone()).unwrap();
        assert_eq!(storage.load_drafts().unwrap(), vec![(String::new(), draft.clone())]);

        let other = Draft {
            text: "second".into(),
            attachments: Vec::new(),
        };
        storage.save_draft("s1", other.clone()).unwrap();
        let drafts = storage.load_drafts().unwrap();
        assert_eq!(drafts.len(), 2);
        assert!(drafts.contains(&(String::new(), draft.clone())));
        assert!(drafts.contains(&("s1".to_owned(), other)));

        let replaced = Draft {
            text: "changed".into(),
            attachments: Vec::new(),
        };
        storage.save_draft("", replaced.clone()).unwrap();
        let drafts = storage.load_drafts().unwrap();
        assert!(drafts.contains(&(String::new(), replaced)));

        storage.save_draft("", Draft::default()).unwrap();
        let drafts = storage.load_drafts().unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].0, "s1");

        storage.delete_draft("s1").unwrap();
        assert!(storage.load_drafts().unwrap().is_empty());
        storage.delete_draft("missing").unwrap();
    }

    #[test]
    fn keeps_shared_attachments_until_the_last_session_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageHandle::open(dir.path().to_path_buf()).unwrap();
        let first = sample_session();
        let mut second = sample_session();
        second.id = "s2".into();
        storage.save_session(first).unwrap();
        storage.save_session(second).unwrap();
        storage.save_original("f1", b"data".to_vec()).unwrap();

        storage.delete_session("s1").unwrap();
        assert_eq!(storage.load_session("s1").unwrap(), None);
        assert_eq!(storage.load_original("f1").unwrap(), Some(b"data".to_vec()));
        assert!(storage.load_session("s2").unwrap().is_some());
        assert!(storage.file_path("f1").exists());

        storage.delete_session("s2").unwrap();
        assert_eq!(storage.load_session("s2").unwrap(), None);
        assert_eq!(storage.load_original("f1").unwrap(), None);
        assert!(!storage.file_path("f1").exists());
    }
}
