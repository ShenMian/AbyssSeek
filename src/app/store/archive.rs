use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use nsh_core::prelude::*;

use super::{AppStore, SearchPanelState, ToastKind};
use crate::domain::latest_reminder::format_local_date;
use crate::domain::types::{Session, SessionSummary, now_ms};
use crate::storage::archive::{check_archive_format, format_backup_file_name, parse_archive};

const MAX_IMPORT_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
const EXPORT_TEMP_DIR: &str = "abyssseek-exports";

async fn write_mobile_export(file_name: String, bytes: Vec<u8>) -> Result<PathBuf, String> {
    blocking(move || {
        let dir = std::env::temp_dir().join(EXPORT_TEMP_DIR);
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let path = dir.join(file_name);
        std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
        Ok::<_, String>(path)
    })
    .await
    .map_err(|error| error.to_string())?
}

impl AppStore {
    pub fn export_table_csv(self, csv: String) {
        let locale = self.locale();
        let file_name = format!("table-{}.csv", format_local_date(now_ms()));
        let mobile = crate::app::layout::is_mobile();
        self.spawn_task(async move {
            let failed = |message: String, store: AppStore| {
                let text = crate::translate_args(
                    store.locale(),
                    "table.export.failed",
                    &[("message", &message)],
                );
                store.show_toast(text, ToastKind::Error);
            };
            if mobile {
                match write_mobile_export(file_name, csv.into_bytes()).await {
                    Ok(path) => {
                        if let Err(error) = open_path(path.clone()).await {
                            log::warn!("could not open exported table: {error}");
                        }
                        let text = crate::translate_args(
                            locale,
                            "table.exported",
                            &[("path", &path.display().to_string())],
                        );
                        self.show_toast(text, ToastKind::Success);
                    }
                    Err(error) => failed(error, self),
                }
                return;
            }
            let picked = file_dialog()
                .title(crate::translate(locale, "download"))
                .file_name(file_name)
                .filter(nsh_core::file_dialog::FileFilter::new("CSV", ["csv"]))
                .save_file()
                .await;
            match picked {
                Ok(Some(path)) => {
                    let path_for_write = path.clone();
                    let written = blocking(move || {
                        std::fs::write(&path_for_write, csv).map_err(|error| error.to_string())
                    })
                    .await;
                    match written {
                        Ok(Ok(())) => {
                            let text = crate::translate_args(
                                locale,
                                "table.exported",
                                &[("path", &path.display().to_string())],
                            );
                            self.show_toast(text, ToastKind::Success);
                        }
                        Ok(Err(error)) => failed(error, self),
                        Err(error) => failed(error.to_string(), self),
                    }
                }
                Ok(None) => {}
                Err(error) => failed(error.to_string(), self),
            }
        });
    }

    pub fn open_import_confirm(self, path: PathBuf) {
        if self.history_busy() {
            return;
        }
        self.import_status.set(None);
        self.import_confirm_path.set(Some(path));
    }

    pub fn cancel_import_confirm(self) {
        self.import_confirm_path.set(None);
    }

    pub fn confirm_import(self) {
        let Some(path) = self.import_confirm_path.with(|path| path.clone()) else {
            return;
        };
        if self.history_busy() {
            return;
        }
        self.import_confirm_path.set(None);
        self.stop_read_aloud();
        self.cancel_voice_input();
        self.import_status.set(None);
        self.import_progress.set(Some((0, 0)));
        self.importing_history.set(true);
        let store = self;
        self.spawn_task(async move {
            let read = blocking(move || {
                let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
                if metadata.len() > MAX_IMPORT_ARCHIVE_BYTES {
                    return Err("archive is too large".to_owned());
                }
                std::fs::read(path).map_err(|error| error.to_string())
            })
            .await;
            match read {
                Ok(Ok(bytes)) => store.run_import(bytes),
                _ => store.finish_import_failed(),
            }
        });
    }

    fn finish_import_failed(self) {
        self.importing_history.set(false);
        self.import_progress.set(None);
        let locale = self.locale();
        self.import_status.set(Some((
            crate::translate(locale, "history.import.failed").to_owned(),
            true,
        )));
    }

    fn run_import(self, bytes: Vec<u8>) {
        let storage = self.storage.get();
        let bytes = Arc::new(bytes);
        self.spawn_task(async move {
            let bytes_for_check = bytes.clone();
            let checked = blocking(move || check_archive_format(&bytes_for_check)).await;
            match checked {
                Ok(Ok(())) => {}
                _ => {
                    self.finish_import_failed();
                    return;
                }
            }
            let running: Vec<String> = self.streaming.with(|ids| ids.clone());
            for id in &running {
                self.stop_reply(id);
            }
            self.cancel_all_auto_renames();
            let bytes_for_parse = bytes.clone();
            let parsed = blocking(move || parse_archive(&bytes_for_parse)).await;
            let parsed = match parsed {
                Ok(Ok(parsed)) => parsed,
                _ => {
                    self.finish_import_failed();
                    return;
                }
            };
            drop(bytes);
            let count = parsed.sessions.len();
            self.import_progress.set(Some((0, count)));
            let (progress_tx, mut progress_rx) =
                tokio::sync::mpsc::unbounded_channel::<(usize, usize)>();
            let progress_store = self;
            let progress_future = async move {
                while let Some(update) = progress_rx.recv().await {
                    progress_store.import_progress.set(Some(update));
                }
            };
            let replaced = {
                let storage = storage.clone();
                let storage_future = blocking(move || {
                    storage.replace_history_with_progress(
                        parsed.sessions,
                        parsed.images,
                        progress_tx,
                    )
                });
                let (result, _) = tokio::join!(storage_future, progress_future);
                result
            };
            self.importing_history.set(false);
            self.import_progress.set(None);
            match replaced {
                Ok(Ok(summaries)) => {
                    self.reset_history_state(summaries);
                    let locale = self.locale();
                    let key = if count == 1 {
                        "history.imported.one"
                    } else {
                        "history.imported"
                    };
                    let text =
                        crate::translate_args(locale, key, &[("count", &count.to_string())]);
                    self.import_status.set(Some((text, false)));
                }
                _ => {
                    self.finish_import_failed();
                }
            }
        });
    }

    pub fn export_history(self) {
        if self.history_busy() || self.sessions.with(Vec::is_empty) {
            return;
        }
        let mobile = crate::app::layout::is_mobile();
        let locale = self.locale();
        let summaries = self.sessions.with(|sessions| sessions.clone());
        let cached: HashMap<String, Session> = self.cache.with(|cache| cache.clone());
        let storage = self.storage.get();
        self.export_status.set(None);
        self.exporting_history.set(true);
        self.spawn_task(async move {
            let result = blocking(move || {
                let mut cached = cached;
                let mut sessions = Vec::with_capacity(summaries.len());
                for summary in summaries {
                    let session = if let Some(mut session) = cached.remove(&summary.id) {
                        session.title = summary.title.clone();
                        session
                    } else {
                        storage.load_session(&summary.id)?.ok_or_else(|| {
                            format!("history session disappeared during export: {}", summary.id)
                        })?
                    };
                    sessions.push(session);
                }
                let bytes = storage.export_archive(sessions, locale)?;
                Ok::<_, String>(bytes)
            })
            .await;
            self.exporting_history.set(false);
            let failed = |message: String, store: AppStore| {
                let locale = store.locale();
                let text = crate::translate_args(
                    locale,
                    "history.export.failed",
                    &[("message", &message)],
                );
                store.export_status.set(Some((text, true)));
            };
            match result {
                Ok(Ok(bytes)) => {
                    let name = format_backup_file_name(&format_local_date(now_ms()));
                    let locale = self.locale();
                    if mobile {
                        match write_mobile_export(name, bytes).await {
                            Ok(path) => {
                                if let Err(error) = open_path(path.clone()).await {
                                    log::warn!("could not open exported archive: {error}");
                                }
                                let text = crate::translate_args(
                                    locale,
                                    "history.exported",
                                    &[("path", &path.display().to_string())],
                                );
                                self.export_status.set(Some((text, false)));
                            }
                            Err(error) => failed(error, self),
                        }
                        return;
                    }
                    let picked = file_dialog()
                        .title(crate::translate(locale, "export.all.label"))
                        .file_name(name)
                        .filter(nsh_core::file_dialog::FileFilter::new(
                            "ZIP archive",
                            ["zip"],
                        ))
                        .save_file();
                    match picked.await {
                        Ok(Some(path)) => {
                            let written = blocking(move || std::fs::write(&path, bytes)).await;
                            if let Ok(Err(error)) = written {
                                failed(error.to_string(), self);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => failed(error, self),
                    }
                }
                Ok(Err(error)) => failed(error, self),
                Err(error) => failed(error.to_string(), self),
            }
        });
    }

    pub fn open_delete_all(self) {
        if !self.history_busy() {
            self.history_delete_open.set(true);
        }
    }

    pub fn cancel_delete_all(self) {
        if !self.history_deleting.with(|busy| *busy) {
            self.history_delete_open.set(false);
        }
    }

    pub fn delete_all_sessions(self) {
        if self.history_busy() {
            return;
        }
        self.stop_read_aloud();
        self.cancel_voice_input();
        self.history_deleting.set(true);
        let running: Vec<String> = self.streaming.with(|ids| ids.clone());
        for id in &running {
            self.stop_reply(id);
        }
        let storage = self.storage.get();
        self.spawn_task(async move {
            let cleared = blocking(move || storage.clear_history()).await;
            self.history_deleting.set(false);
            match cleared {
                Ok(Ok(_)) => {
                    self.reset_history_state(Vec::new());
                    self.history_delete_open.set(false);
                    let text = crate::translate(self.locale(), "history.deleted").to_owned();
                    self.show_toast(text, ToastKind::Success);
                }
                _ => {
                    self.toast_key("history.delete.failed");
                }
            }
        });
    }

    fn reset_history_state(self, summaries: Vec<SessionSummary>) {
        batch(|| {
            self.sessions.set(summaries);
            self.cache.set(HashMap::new());
            self.cache_order.with(|order| order.clear());
            self.branch_revision
                .update(|revision| *revision = revision.wrapping_add(1));
            self.active_id.set(None);
            self.session_loading.set(false);
            self.session_error.set(false);
            self.pending_focus.set(None);
            self.message_focus.set(None);
            self.drafts.set(Vec::new());
            self.queues.set(HashMap::new());
            self.uploads.set(Vec::new());
            self.previews.set(HashMap::new());
            self.preview_failed.set(HashSet::new());
            self.streaming.set(Vec::new());
            self.editing.set(None);
            self.rename_target.set(None);
            self.delete_target.set(None);
            self.search_panel.set(SearchPanelState::default());
        });
        self.clear_history_search();
        self.cancel_all_auto_renames();
        self.cancels.with(|cancels| cancels.clear());
        self.title_requests.with(|requests| requests.clear());
        self.selections.with(|selections| selections.clear());
        self.draft_save_generation.with(|gens| gens.clear());
    }
}
