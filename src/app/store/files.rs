use std::{path::PathBuf, time::Duration};

use nsh_core::prelude::*;

use super::{AppStore, IncomingFile, ToastKind, UploadTask};
use crate::api::client::upload_file;
use crate::api::error::{describe_upload_error, is_retryable_api_error};
use crate::domain::branches::visible_message_refs;
use crate::domain::types::{Message, Session, create_id};
use crate::storage::db::{Draft, DraftAttachment};

struct UploadSpec {
    key: String,
    id: String,
    name: String,
    mime: String,
    is_image: bool,
    bytes: Vec<u8>,
    origin: String,
    api_key: String,
}

impl AppStore {
    pub(super) fn load_previews(self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let failed = self.preview_failed.get();
        let storage = self.storage.get();
        let mut loaded: Vec<(String, String)> = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        self.previews.with(|previews| {
            for id in ids {
                if previews.contains_key(&id) || failed.contains(&id) {
                    continue;
                }
                let path = storage.file_path(&id);
                if path.exists() {
                    loaded.push((id, path.to_string_lossy().into_owned()));
                } else {
                    missing.push(id);
                }
            }
        });
        if !missing.is_empty() {
            self.preview_failed.update(|failed| failed.extend(missing));
        }
        if loaded.is_empty() {
            return;
        }
        self.previews.update(|previews| {
            for (id, path) in loaded {
                previews.insert(id, path);
            }
        });
    }

    pub fn open_message_file(self, id: &str, name: &str) {
        let storage = self.storage.get();
        let id = id.to_owned();
        let name = name.to_owned();
        self.spawn_task(async move {
            let opened = blocking(move || -> Result<PathBuf, String> {
                let bytes = storage
                    .load_original(&id)?
                    .ok_or_else(|| "attachment original is missing".to_owned())?;
                let dir = std::env::temp_dir().join("abyssseek-files");
                std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                let prefix: String = id
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                    .collect();
                let clean_name: String = name
                    .chars()
                    .map(|c| {
                        if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let clean_name = clean_name.trim();
                let file_name = if clean_name.is_empty() {
                    "attachment"
                } else {
                    clean_name
                };
                let path = dir.join(format!("{prefix}-{file_name}"));
                if !path.exists() {
                    std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
                }
                Ok(path)
            })
            .await;
            if let Ok(Ok(path)) = opened {
                drop(open_path(path));
            }
        });
    }

    pub(super) fn load_session_previews(self, session: &Session) {
        let mut ids = Vec::new();
        for message in visible_message_refs(session) {
            if let Message::User(user) = message {
                for file in &user.files {
                    if file.is_image {
                        ids.push(file.id.clone());
                    }
                }
            }
        }
        self.load_previews(ids);
    }

    // -----------------------------------------------------------------------
    // Drafts, uploads and sending
    // -----------------------------------------------------------------------

    pub fn draft_for(self, key: &str) -> Draft {
        self.drafts.with(|drafts| {
            drafts
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, draft)| draft.clone())
                .unwrap_or_default()
        })
    }

    pub(super) fn set_draft(self, key: &str, draft: Draft) -> Draft {
        self.drafts.update(|drafts| {
            if draft.is_empty() {
                drafts.retain(|(k, _)| k != key);
            } else if let Some((_, existing)) = drafts.iter_mut().find(|(k, _)| k == key) {
                *existing = draft.clone();
            } else {
                drafts.push((key.to_owned(), draft.clone()));
            }
        });
        draft
    }

    pub(super) fn take_draft(self, key: &str) -> Draft {
        let draft = self.draft_for(key);
        self.drafts.update(|drafts| drafts.retain(|(k, _)| k != key));
        self.persist_draft_now(key.to_owned());
        draft
    }

    pub(super) fn forget_previews(self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        self.previews
            .update(|previews| previews.retain(|id, _| !ids.contains(id)));
        self.preview_failed
            .update(|failed| failed.retain(|id| !ids.contains(id)));
        self.uploads
            .update(|uploads| uploads.retain(|(id, _)| !ids.contains(id)));
    }

    pub(super) fn persist_draft_now(self, key: String) {
        let generation = self.draft_save_generation.with(|map| {
            let generation = map.entry(key.clone()).or_insert(0);
            *generation += 1;
            *generation
        });
        let draft = self.draft_for(&key);
        let storage = self.storage.get();
        let cleanup_key = key.clone();
        self.spawn_task(async move {
            let _ = blocking(move || {
                if draft.is_empty() {
                    storage.delete_draft(&key)
                } else {
                    storage.save_draft(&key, draft)
                }
            })
            .await;
            self.draft_save_generation.with(|map| {
                if map.get(&cleanup_key).copied() == Some(generation) {
                    map.remove(&cleanup_key);
                }
            });
        });
    }

    fn schedule_draft_save(self, key: String) {
        let generation = self.draft_save_generation.with(|map| {
            let generation = map.entry(key.clone()).or_insert(0);
            *generation += 1;
            *generation
        });
        let save_key = key.clone();
        self.spawn_task(async move {
            timer(Duration::from_millis(250)).await;
            let current = self
                .draft_save_generation
                .with(|map| map.get(&save_key).copied().unwrap_or(0));
            if current != generation {
                return;
            }
            let draft = self.draft_for(&save_key);
            let storage = self.storage.get();
            let key = save_key.clone();
            let _ = blocking(move || storage.save_draft(&key, draft)).await;
        });
    }

    pub fn set_draft_text(self, key: &str, text: String) {
        let mut draft = self.draft_for(key);
        if draft.text == text {
            return;
        }
        draft.text = text;
        let key_owned = key.to_owned();
        let draft = self.set_draft(&key_owned, draft);
        let _ = draft;
        self.schedule_draft_save(key_owned);
    }

    pub fn upload_task(self, id: &str) -> Option<UploadTask> {
        self.uploads.with(|uploads| {
            uploads
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, task)| task.clone())
        })
    }

    pub(super) fn set_upload_task(self, id: &str, task: Option<UploadTask>) {
        self.uploads.update(|uploads| {
            uploads.retain(|(key, _)| key != id);
            if let Some(task) = task {
                uploads.push((id.to_owned(), task));
            }
        });
    }

    pub fn draft_ready(self, key: &str) -> bool {
        let draft = self.draft_for(key);
        if draft.text.trim().is_empty() && draft.attachments.is_empty() {
            return false;
        }
        draft.attachments.iter().all(|attachment| {
            matches!(self.upload_task(&attachment.id), Some(UploadTask::Ready(_)))
        })
    }

    pub fn add_incoming_files(self, key: &str, files: Vec<IncomingFile>) {
        if self.importing_history.with(|busy| *busy) || files.is_empty() {
            return;
        }
        if !self.ensure_api_key() {
            return;
        }
        let current = self.draft_for(key);
        for file in &files {
            if !is_accepted_ext(&file.name) {
                self.toast_key("upload.unsupported.format");
                return;
            }
            let max_mb = max_size_mb(&file.name, is_image_mime(&file.mime));
            if file.bytes.len() as u64 > max_mb * 1024 * 1024 {
                let locale = self.locale();
                let text = crate::translate_args(locale, "upload.max.mb.size", &[("size", &max_mb.to_string())]);
                self.show_toast(text, ToastKind::Error);
                return;
            }
        }
        if current.attachments.len() + files.len() > 50 {
            let locale = self.locale();
            let text = crate::translate_args(locale, "upload.max.files", &[("count", "50")]);
            self.show_toast(text, ToastKind::Error);
            return;
        }
        let key_owned = key.to_owned();
        let origin = self.settings.with(|settings| settings.api_origin.clone());
        let api_key = self.settings.with(|settings| settings.api_key().to_owned());
        let mut draft = self.draft_for(&key_owned);
        let mut pending_uploads = Vec::with_capacity(files.len());
        for file in files {
            let id = create_id();
            let mime = if file.mime.is_empty() {
                mime_for_name(&file.name).to_owned()
            } else {
                file.mime
            };
            let is_image = is_image_mime(&mime);
            let meta = DraftAttachment {
                id: id.clone(),
                name: file.name.clone(),
                size: file.bytes.len() as u64,
                mime_type: mime.clone(),
                is_image,
                server_id: None,
            };
            draft.attachments.push(meta);
            pending_uploads.push((id, file.name, mime, is_image, file.bytes));
        }
        batch(|| {
            self.set_draft(&key_owned, draft);
            for (id, _, _, _, _) in &pending_uploads {
                self.set_upload_task(id, Some(UploadTask::Uploading));
            }
        });
        self.persist_draft_now(key_owned.clone());
        for (id, name, mime, is_image, bytes) in pending_uploads {
            self.upload_draft_attachment(UploadSpec {
                key: key_owned.clone(),
                id,
                name,
                mime,
                is_image,
                bytes,
                origin: origin.clone(),
                api_key: api_key.clone(),
            });
        }
    }

    fn upload_draft_attachment(self, spec: UploadSpec) {
        let UploadSpec {
            key,
            id,
            name,
            mime,
            is_image,
            bytes,
            origin,
            api_key,
        } = spec;
        let storage = self.storage.get();
        let upload_id = id.clone();
        let origin_for_task = origin;
        let name_for_task = name.clone();
        let mime_for_task = mime;
        let api_key_for_task = api_key;
        let purpose = upload_purpose(&name, is_image).map(str::to_owned);
        self.spawn_task(async move {
            let gate = self.upload_gate.get();
            let Ok(_permit) = gate.acquire_owned().await else {
                return;
            };
            let bytes_for_save = bytes.clone();
            let saved = blocking(move || storage.save_original(&upload_id, bytes_for_save)).await;
            if !matches!(saved, Ok(Ok(()))) {
                self.set_upload_task(
                    &id,
                    Some(UploadTask::Failed {
                        key: "upload.file.status.failed".into(),
                        param: None,
                        retryable: true,
                    }),
                );
                return;
            }
            if is_image {
                let path = self
                    .storage
                    .get()
                    .file_path(&id)
                    .to_string_lossy()
                    .into_owned();
                self.previews.update(|previews| {
                    previews.insert(id.clone(), path);
                });
            }
            let result = background(async move {
                upload_file(
                    &origin_for_task,
                    &api_key_for_task,
                    &name_for_task,
                    &mime_for_task,
                    bytes,
                    purpose.as_deref(),
                )
                .await
            })
            .await;
            match result {
                Ok(Ok(file)) => {
                    self.set_upload_task(&id, Some(UploadTask::Ready(file.id.clone())));
                    if self.drafts.with(|drafts| drafts.iter().any(|(k, _)| k == &key)) {
                        let mut draft = self.draft_for(&key);
                        if let Some(attachment) = draft.attachments.iter_mut().find(|a| a.id == id) {
                            attachment.server_id = Some(file.id);
                        }
                        self.set_draft(&key, draft);
                        self.persist_draft_now(key.clone());
                    }
                }
                Ok(Err(error)) => {
                    let error_key = describe_upload_error(&error);
                    let retryable = is_retryable_api_error(&error);
                    self.set_upload_task(
                        &id,
                        Some(UploadTask::Failed {
                            key: error_key.to_owned(),
                            param: None,
                            retryable,
                        }),
                    );
                }
                Err(_) => {
                    self.set_upload_task(
                        &id,
                        Some(UploadTask::Failed {
                            key: "upload.file.status.failed".into(),
                            param: None,
                            retryable: true,
                        }),
                    );
                }
            }
        });
    }

    pub fn retry_draft_attachment(self, key: &str, id: &str) {
        if self.importing_history.with(|busy| *busy) || !self.ensure_api_key() {
            return;
        }
        let draft = self.draft_for(key);
        let Some(attachment) = draft.attachments.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        if matches!(self.upload_task(id), Some(UploadTask::Uploading)) {
            return;
        }
        let storage = self.storage.get();
        let load_id = id.to_owned();
        let origin = self.settings.with(|settings| settings.api_origin.clone());
        let api_key = self.settings.with(|settings| settings.api_key().to_owned());
        let key_owned = key.to_owned();
        self.set_upload_task(id, Some(UploadTask::Uploading));
        let id_owned = id.to_owned();
        self.spawn_task(async move {
            let loaded = blocking(move || storage.load_original(&load_id)).await;
            match loaded {
                Ok(Ok(Some(bytes))) => {
                    self.set_upload_task(&id_owned, None);
                    self.upload_draft_attachment(UploadSpec {
                        key: key_owned,
                        id: id_owned.clone(),
                        name: attachment.name,
                        mime: attachment.mime_type,
                        is_image: attachment.is_image,
                        bytes,
                        origin,
                        api_key,
                    });
                }
                _ => {
                    self.set_upload_task(
                        &id_owned,
                        Some(UploadTask::Failed {
                            key: "upload.file.status.failed".into(),
                            param: None,
                            retryable: true,
                        }),
                    );
                }
            }
        });
    }

    pub fn remove_draft_attachment(self, key: &str, id: &str) {
        if self.importing_history.with(|busy| *busy) {
            return;
        }
        let mut draft = self.draft_for(key);
        draft.attachments.retain(|attachment| attachment.id != id);
        self.set_draft(key, draft);
        self.set_upload_task(id, None);
        self.forget_previews(&[id.to_owned()]);
        let id_owned = id.to_owned();
        self.persist_draft_now(key.to_owned());
        let storage = self.storage.get();
        self.spawn_task(async move {
            let _ = blocking(move || storage.delete_original(&id_owned)).await;
        });
    }

    pub fn accept_paths(self, key: &str, paths: Vec<PathBuf>) {
        if self.importing_history.with(|busy| *busy) || paths.is_empty() {
            return;
        }
        if !self.ensure_api_key() {
            return;
        }
        if self.draft_for(key).attachments.len() + paths.len() > 50 {
            let locale = self.locale();
            let text = crate::translate_args(locale, "upload.max.files", &[("count", "50")]);
            self.show_toast(text, ToastKind::Error);
            return;
        }
        let key_owned = key.to_owned();
        let locale = self.locale();
        self.spawn_task(async move {
            enum PathError {
                UnsupportedFormat,
                MaxSize(u64),
            }
            let loaded = blocking(move || -> Result<Vec<IncomingFile>, PathError> {
                let mut files = Vec::with_capacity(paths.len());
                for path in paths {
                    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                        log::warn!("invalid file name {}", path.display());
                        continue;
                    };
                    if !is_accepted_ext(name) {
                        return Err(PathError::UnsupportedFormat);
                    }
                    let max_mb = max_size_mb(name, is_image_mime(mime_for_name(name)));
                    let size = match std::fs::metadata(&path) {
                        Ok(metadata) => metadata.len(),
                        Err(error) => {
                            log::warn!("could not read {}: {error}", path.display());
                            continue;
                        }
                    };
                    if size > max_mb * 1024 * 1024 {
                        return Err(PathError::MaxSize(max_mb));
                    }
                    match read_incoming_path(&path) {
                        Ok(file) => files.push(file),
                        Err(error) => log::warn!("could not read {}: {error}", path.display()),
                    }
                }
                Ok(files)
            })
            .await;
            match loaded {
                Ok(Ok(files)) => self.add_incoming_files(&key_owned, files),
                Ok(Err(PathError::UnsupportedFormat)) => {
                    self.toast_key("upload.unsupported.format");
                }
                Ok(Err(PathError::MaxSize(max_mb))) => {
                    let text = crate::translate_args(
                        locale,
                        "upload.max.mb.size",
                        &[("size", &max_mb.to_string())],
                    );
                    self.show_toast(text, ToastKind::Error);
                }
                Err(_) => {}
            }
        });
    }

    fn append_draft_files_from_uris(self, key: &str, uris: &[String]) {
        let mut paths = Vec::new();
        for uri in uris {
            if let Ok(url) = url::Url::parse(uri)
                && let Ok(path) = url.to_file_path() {
                    paths.push(path);
                }
        }
        self.accept_paths(key, paths);
    }

    pub fn handle_paste(self, key: &str, event: &PasteEvent) {
        let mut files = Vec::new();
        for file in &event.files {
            files.push(IncomingFile {
                name: file.name.clone(),
                mime: file.mime.clone(),
                bytes: file.data.to_vec(),
            });
        }
        let has_attachments =
            !files.is_empty() || !event.uris.is_empty() || !event.too_large.is_empty();
        if !files.is_empty() {
            self.add_incoming_files(key, files);
        }
        if !event.uris.is_empty() {
            self.append_draft_files_from_uris(key, &event.uris);
        }
        if !event.too_large.is_empty() {
            let locale = self.locale();
            let text = crate::translate_args(locale, "upload.max.mb.size", &[("size", "64")]);
            self.show_toast(text, ToastKind::Error);
        }
        if !has_attachments && !event.text.is_empty() {
            self.insert_transcript(key, &event.text);
        }
    }

    pub fn handle_drop(self, key: &str, event: &FileDropEvent) {
        let mut files = Vec::new();
        for file in &event.files {
            files.push(IncomingFile {
                name: file.name.clone(),
                mime: file.mime.clone(),
                bytes: file.data.bytes().to_vec(),
            });
        }
        if !files.is_empty() {
            self.add_incoming_files(key, files);
        }
        if !event.uris.is_empty() {
            self.append_draft_files_from_uris(key, &event.uris);
        }
    }

    // -----------------------------------------------------------------------
}

// File helpers
// ---------------------------------------------------------------------------

const ACCEPTED_EXTS: &[&str] = &[
    "wxml", "wxss", "wxs", "axml", "acss", "sjs", "swan", "ttml", "ttss", "qml", "qss",
    "pdf", "png", "jpg", "jpeg", "svg", "svgz", "bmp", "gif", "webp", "ico", "xbm", "dib",
    "pjp", "tif", "tiff", "pjpeg", "avif", "apng", "jfif", "txt", "md", "markdown", "csv",
    "tsv", "html", "htm", "xhtml", "json", "json5", "jsonld", "log", "dot", "go", "h", "c",
    "cpp", "cxx", "cc", "hpp", "hh", "hxx", "cs", "java", "js", "jsx", "css", "scss", "less",
    "jsp", "php", "py", "py3", "pyw", "pyi", "asp", "yaml", "yml", "ini", "conf", "cfg",
    "toml", "properties", "ts", "tsx", "rs", "nsh", "swift", "kt", "kts", "scala", "rb",
    "lua", "r", "dart", "ex", "exs", "erl", "hrl", "hs", "lhs", "ml", "mli", "clj", "cljs",
    "sh", "bash", "zsh", "fish", "bat", "cmd", "ps1", "psm1", "sql", "graphql", "gql",
    "proto", "xml", "xsd", "xsl", "xslt", "vue", "svelte", "astro", "dockerfile", "gradle",
    "groovy", "makefile", "mk", "cmake", "diff", "patch", "rst", "adoc", "asciidoc",
    "bib", "tex", "ltx", "sty", "cls", "doc", "docx", "ppt", "pptx", "xls", "xlsx",
    "epub", "mobi", "rtf", "odt", "ods", "odp", "avifs",
];

pub fn accepted_extensions() -> Vec<&'static str> {
    ACCEPTED_EXTS.to_vec()
}

pub fn is_accepted_ext(name: &str) -> bool {
    let dot = name.rfind('.');
    let ext = dot.filter(|i| *i > 0).map(|i| name[i + 1..].to_ascii_lowercase());
    ext.is_some_and(|ext| ACCEPTED_EXTS.contains(&ext.as_str()))
}

fn get_ext(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn mime_for_name(name: &str) -> &'static str {
    match get_ext(name).as_str() {
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" | "pjpeg" | "pjp" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" | "svgz" => "image/svg+xml",
        "bmp" | "dib" => "image/bmp",
        "ico" | "cur" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "avif" | "avifs" => "image/avif",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" | "json5" | "jsonld" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

pub fn is_image_mime(mime: &str) -> bool {
    mime.starts_with("image/")
}

pub fn upload_purpose(name: &str, is_image: bool) -> Option<&'static str> {
    if is_image {
        return None;
    }
    match get_ext(name).as_str() {
        "pdf" | "doc" | "docx" | "ppt" | "pptx" => Some("rich_layout_recognition"),
        _ => Some("user_data"),
    }
}

fn max_size_mb(name: &str, is_image: bool) -> u64 {
    if upload_purpose(name, is_image) == Some("user_data") {
        32
    } else {
        64
    }
}

pub fn read_incoming_path(path: &std::path::Path) -> Result<IncomingFile, String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "invalid file name".to_owned())?
        .to_owned();
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let mime = mime_for_name(&name).to_owned();
    Ok(IncomingFile { name, mime, bytes })
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", units[unit])
    } else {
        format!("{:.0} {}", value, units[unit])
    }
}

pub fn draft_error_text(store: AppStore, key: &str, param: Option<&str>) -> String {
    let locale = store.locale();
    match param {
        Some(param) => crate::translate_args(locale, key, &[("limit", param), ("size", param)]),
        None => crate::translate(locale, key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_attachment_file_names() {
        assert!(is_accepted_ext("photo.JPG"));
        assert!(is_accepted_ext("README.MD"));
        assert!(is_accepted_ext("data.tar.rs"));
        assert!(!is_accepted_ext(".png"));
        assert!(!is_accepted_ext("archive.gz"));
        assert!(!is_accepted_ext("file"));
        assert!(!is_accepted_ext("file."));
        assert!(accepted_extensions().contains(&"pdf"));
        assert!(accepted_extensions().contains(&"rs"));

        assert_eq!(mime_for_name("a.PNG"), "image/png");
        assert_eq!(mime_for_name("a.jpeg"), "image/jpeg");
        assert_eq!(mime_for_name("a.svgz"), "image/svg+xml");
        assert_eq!(mime_for_name("a.MD"), "text/markdown");
        assert_eq!(mime_for_name("a.unknown"), "application/octet-stream");
        assert_eq!(mime_for_name(".png"), "application/octet-stream");
        assert!(is_image_mime("image/png"));
        assert!(!is_image_mime("text/plain"));
        assert!(!is_image_mime("IMAGE/PNG"));
    }

    #[test]
    fn chooses_upload_purpose_and_size_limit() {
        assert_eq!(upload_purpose("a.pdf", true), None);
        assert_eq!(upload_purpose("a.pdf", false), Some("rich_layout_recognition"));
        assert_eq!(upload_purpose("a.DOCX", false), Some("rich_layout_recognition"));
        assert_eq!(upload_purpose("a.pptx", false), Some("rich_layout_recognition"));
        assert_eq!(upload_purpose("a.txt", false), Some("user_data"));
        assert_eq!(upload_purpose("a.rs", false), Some("user_data"));
        assert_eq!(upload_purpose("a.unknown", false), Some("user_data"));

        assert_eq!(max_size_mb("a.pdf", false), 64);
        assert_eq!(max_size_mb("a.pdf", true), 64);
        assert_eq!(max_size_mb("a.docx", false), 64);
        assert_eq!(max_size_mb("a.txt", false), 32);
        assert_eq!(max_size_mb("a.png", true), 64);
        assert_eq!(max_size_mb("a.unknown", false), 32);
    }

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(10 * 1024), "10 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.0 GB");
    }

    #[test]
    fn reads_incoming_files_with_inferred_mime_type() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, b"hello").unwrap();
        let incoming = read_incoming_path(&path).unwrap();
        assert_eq!(incoming.name, "note.md");
        assert_eq!(incoming.mime, "text/markdown");
        assert_eq!(incoming.bytes, b"hello".to_vec());

        assert!(read_incoming_path(&dir.path().join("missing.txt")).is_err());
    }
}
