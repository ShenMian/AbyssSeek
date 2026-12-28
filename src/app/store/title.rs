use nsh_core::prelude::*;

use super::AppStore;
use crate::api::client::{CancelToken, generate_title};
use crate::api::error::{ApiCondition, ApiError, classify_api_error};
use crate::domain::branches::normalize_session;
use crate::domain::title::{
    build_title_request_body, build_title_transcript, sanitize_generated_title,
};

impl AppStore {
    pub fn is_auto_renaming(&self, id: &str) -> bool {
        self.auto_renaming.with(|ids| ids.contains(id))
    }

    pub fn cancel_auto_rename(self, id: &str) {
        let cancel = self
            .auto_rename_cancels
            .with(|cancels| cancels.remove(id));
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        self.auto_renaming.update(|ids| {
            ids.remove(id);
        });
    }

    pub fn cancel_all_auto_renames(self) {
        let cancels: Vec<CancelToken> = self
            .auto_rename_cancels
            .with(|cancels| cancels.drain().map(|(_, token)| token).collect());
        for cancel in cancels {
            cancel.cancel();
        }
        self.auto_renaming.update(|ids| {
            ids.clear();
        });
    }

    pub fn auto_rename_session(self, id: String) {
        if id.is_empty()
            || self.importing_history.with(|busy| *busy)
            || self.history_deleting.with(|busy| *busy)
        {
            return;
        }
        if !self.ensure_api_key() {
            return;
        }
        if self.auto_renaming.with(|ids| ids.contains(&id)) {
            return;
        }
        let exists = self
            .sessions
            .with(|sessions| sessions.iter().any(|session| session.id == id));
        if !exists {
            return;
        }
        self.title_requests.with(|requests| {
            requests.remove(&id);
        });

        let cancel = CancelToken::new();
        self.auto_rename_cancels.with(|cancels| {
            cancels.insert(id.clone(), cancel.clone());
        });
        self.auto_renaming.update(|ids| {
            ids.insert(id.clone());
        });

        let cached = self.session_by_id_untracked(&id);
        let storage = self.storage.get();
        let settings = self.settings_snapshot();
        let origin = settings.api_origin.clone();
        let api_key = settings.api_key().to_owned();
        let locale = settings.locale;
        let store = self;

        self.spawn_task(async move {
            let result = async {
                let session = match cached {
                    Some(session) => Some(session),
                    None => {
                        let load_id = id.clone();
                        match blocking(move || storage.load_session(&load_id)).await {
                            Ok(Ok(Some(session))) => Some(normalize_session(session)),
                            _ => None,
                        }
                    }
                };
                if cancel.is_cancelled() {
                    return AutoRenameOutcome::Cancelled;
                }
                let Some(session) = session else {
                    return AutoRenameOutcome::Failed(None);
                };
                let Some(transcript) = build_title_transcript(&session) else {
                    return AutoRenameOutcome::Failed(None);
                };
                let body = build_title_request_body(locale, &transcript);
                let cancel_for_task = cancel.clone();
                let generated = background(async move {
                    generate_title(&origin, &api_key, body, &cancel_for_task).await
                })
                .await;
                if cancel.is_cancelled() {
                    return AutoRenameOutcome::Cancelled;
                }
                match generated {
                    Ok(Ok(raw)) => match sanitize_generated_title(&raw) {
                        Some(title) => AutoRenameOutcome::Success(title),
                        None => AutoRenameOutcome::Failed(None),
                    },
                    Ok(Err(error)) => AutoRenameOutcome::Failed(Some(error)),
                    Err(_) => AutoRenameOutcome::Failed(None),
                }
            }
            .await;

            store.auto_rename_cancels.with(|cancels| {
                cancels.remove(&id);
            });
            store.auto_renaming.update(|ids| {
                ids.remove(&id);
            });

            if cancel.is_cancelled() {
                return;
            }
            let still_exists = store
                .sessions
                .with(|sessions| sessions.iter().any(|session| session.id == id));
            if !still_exists {
                return;
            }

            match result {
                AutoRenameOutcome::Cancelled => {}
                AutoRenameOutcome::Success(title) => {
                    store.apply_session_title(id, title);
                }
                AutoRenameOutcome::Failed(error) => {
                    let key = error
                        .as_ref()
                        .map(classify_auto_rename_error)
                        .unwrap_or("session.auto_rename.failed");
                    store.toast_key(key);
                }
            }
        });
    }

    fn apply_session_title(self, id: String, title: String) {
        if self.importing_history.with(|busy| *busy) || self.history_deleting.with(|busy| *busy) {
            return;
        }
        self.title_requests.with(|requests| {
            requests.remove(&id);
        });
        let loaded = self.cache.with(|cache| cache.contains_key(&id));
        if loaded {
            let title_for_session = title.clone();
            self.update_session(&id, move |session| {
                session.title = title_for_session;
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
}

enum AutoRenameOutcome {
    Cancelled,
    Success(String),
    Failed(Option<ApiError>),
}

fn classify_auto_rename_error(error: &ApiError) -> &'static str {
    match classify_api_error(error) {
        ApiCondition::Unauthorized => "reply.invalid.api.key",
        ApiCondition::InsufficientBalance => "reply.insufficient.balance",
        ApiCondition::RateLimited => "reply.rate.limited",
        ApiCondition::ServerBusy => "completion.server.busy.toast",
        ApiCondition::Network => "common.network.error.toast",
        _ => "session.auto_rename.failed",
    }
}
