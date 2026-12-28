use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::{AppStore, ReplyRequest, upload_purpose};
use crate::api::client::{CancelToken, StreamMessage, stream_message, upload_file};
use crate::api::error::{
    ApiError, describe_upload_error, extract_file_ids, get_file_error_code,
    is_retryable_api_error,
};
use crate::domain::latest_reminder::create_latest_reminder;
use crate::domain::reply::{apply_event, get_context_rounds, settle_reply, to_request_messages};
use crate::domain::settings::ThinkingEffort;
use crate::domain::types::{
    ApiErrorKind, AssistantMessage, ChatModel, DEFAULT_MODEL, FileAttachment, Message, ReplyError,
    ReplyStatus, StopReason, now_ms,
};

impl AppStore {
    pub(super) fn stream_reply(self, session_id: &str, initial: AssistantMessage, snapshot: ReplyRequest) {
        let session_id = session_id.to_owned();
        self.spawn_task(async move {
            self.run_stream(&session_id, initial, snapshot).await;
        });
    }

    async fn run_stream(self, session_id: &str, initial: AssistantMessage, snapshot: ReplyRequest) {
        let cancel = CancelToken::new();
        self.cancels.with(|cancels| {
            cancels.insert(session_id.to_owned(), cancel.clone());
        });
        let title_empty = self.session_title_is_empty(session_id);
        if title_empty {
            self.title_requests.with(|requests| {
                requests.insert(session_id.to_owned());
            });
        }
        self.streaming.update(|ids| {
            if !ids.iter().any(|id| id == session_id) {
                ids.push(session_id.to_owned());
            }
        });
        let mut reply = initial;
        let mut final_status = ReplyStatus::Error;
        let mut final_error: Option<ReplyError> = None;
        let mut initial_request = Some(snapshot);
        let mut retry_request: Option<ReplyRequest> = None;
        'attempts: for attempt in 0..3 {
            if cancel.is_cancelled() {
                final_status = ReplyStatus::Stopped;
                final_error = None;
                break;
            }
            let request = if let Some(request) = initial_request.take() {
                request
            } else {
                refresh_request(
                    self,
                    session_id,
                    retry_request.as_ref().expect("retry request"),
                )
            };
            let prepared = self
                .prepare_files(session_id, request, &cancel)
                .await;
            let prepared = match prepared {
                Ok(Some(request)) => request,
                Ok(None) => {
                    final_status = ReplyStatus::Stopped;
                    final_error = None;
                    break;
                }
                Err(error) => {
                    let local_key = describe_upload_error(&error);
                    final_status = ReplyStatus::Error;
                    final_error = Some(ReplyError {
                        kind: ApiErrorKind::Upload,
                        message: String::new(),
                        status: error.status,
                        local_key: Some(local_key.to_owned()),
                        local_param: None,
                        retryable: Some(is_retryable_api_error(&error)),
                    });
                    break;
                }
            };
            let settings = self.settings_snapshot();
            let latest_reminder = if let Some(prefix) = &prepared.prefix {
                prefix.latest_reminder.clone()
            } else {
                Some(create_latest_reminder(&settings, now_ms()))
            };
            reply.latest_reminder = latest_reminder.clone();
            self.replace_reply(session_id, &reply);
            self.persist_session_by_id(session_id);
            let thinking = reply.thinking.unwrap_or(false);
            let search = reply.search.unwrap_or(false);
            let messages = to_request_messages(
                &prepared.history,
                &prepared.question,
                prepared.prefix.as_ref(),
                thinking,
                latest_reminder.as_deref(),
            );
            let title_allowed = self
                .title_requests
                .with(|requests| requests.contains(session_id));
            let body = build_stream_body(
                settings.locale,
                reply.model.unwrap_or(DEFAULT_MODEL),
                thinking,
                settings.thinking_effort,
                search,
                messages,
                title_allowed,
            );
            let origin = settings.api_origin.clone();
            let api_key = settings.api_key().to_owned();
            let attempt_result = self
                .run_stream_attempt(
                    session_id,
                    &mut reply,
                    StreamAttempt {
                        origin,
                        api_key,
                        body,
                        cancel: cancel.clone(),
                        title_allowed,
                    },
                )
                .await;
            match attempt_result {
                AttemptOutcome::Done => {
                    reply = settle_reply(&reply, ReplyStatus::Done, now_ms(), None);
                    final_status = ReplyStatus::Done;
                    final_error = None;
                    break;
                }
                AttemptOutcome::Cancelled => {
                    reply = settle_reply(&reply, ReplyStatus::Stopped, now_ms(), None);
                    final_status = ReplyStatus::Stopped;
                    final_error = None;
                    break;
                }
                AttemptOutcome::Failed { error, received_content } => {
                    if cancel.is_cancelled() {
                        reply = settle_reply(&reply, ReplyStatus::Stopped, now_ms(), None);
                        final_status = ReplyStatus::Stopped;
                        final_error = None;
                        break;
                    }
                    if error.kind == ApiErrorKind::Interrupted && reply.stop_reason.is_some() {
                        reply = settle_reply(&reply, ReplyStatus::Done, now_ms(), None);
                        final_status = ReplyStatus::Done;
                        final_error = None;
                        break;
                    }
                    if attempt < 2
                        && !received_content
                        && get_file_error_code(&error).is_some()
                        && self.reupload_invalidated_files(session_id, &prepared, &error)
                    {
                        let wait_ms = 1000u64 << attempt;
                        let cancelled = wait_cancel(&cancel, Duration::from_millis(wait_ms)).await;
                        if cancelled {
                            reply = settle_reply(&reply, ReplyStatus::Stopped, now_ms(), None);
                            final_status = ReplyStatus::Stopped;
                            final_error = None;
                            break;
                        }
                        retry_request = Some(prepared);
                        reply.status = ReplyStatus::Pending;
                        continue 'attempts;
                    }
                    let reply_error = error.to_reply_error();
                    reply = settle_reply(&reply, ReplyStatus::Error, now_ms(), Some(reply_error.clone()));
                    final_status = ReplyStatus::Error;
                    final_error = Some(reply_error);
                    break;
                }
            }
        }
        // Final bookkeeping.
        if !matches!(final_status, ReplyStatus::Done | ReplyStatus::Stopped | ReplyStatus::Error)
            || reply.status != final_status
        {
            reply = settle_reply(&reply, final_status, now_ms(), final_error);
        }
        self.replace_reply(session_id, &reply);
        self.cancels.with(|cancels| {
            cancels.remove(session_id);
        });
        self.title_requests.with(|requests| {
            requests.remove(session_id);
        });
        self.streaming.update(|ids| ids.retain(|id| id != session_id));
        self.persist_session_by_id(session_id);

        // Auto-dequeue ONLY when the current reply finished normally.
        // Manual Stop or Error pauses the queue and preserves pending items.
        if final_status == ReplyStatus::Done
            && !self.importing_history.with(|busy| *busy)
            && !self.history_deleting.with(|busy| *busy)
            && self.session_allows_new_reply(session_id)
            && let Some(next) = self.pop_front_queued_message(session_id)
        {
            self.dispatch_queued_message(session_id, next);
        }
    }

    async fn run_stream_attempt(
        self,
        session_id: &str,
        reply: &mut AssistantMessage,
        attempt: StreamAttempt,
    ) -> AttemptOutcome {
        let StreamAttempt {
            origin,
            api_key,
            body,
            cancel,
            title_allowed,
        } = attempt;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<StreamMessage>();
        let cancel_for_worker = cancel.clone();
        let worker = background(async move {
            stream_message(&origin, &api_key, body, &cancel_for_worker, |message| {
                let _ = tx.send(message);
            })
            .await;
        });
        let mut block_indexes = HashMap::new();
        let mut received_content = false;
        let mut last_flush = Instant::now();
        let mut first_flush = true;
        let mut outcome = AttemptOutcome::Failed {
            error: ApiError::interrupted(),
            received_content: false,
        };
        while let Some(message) = rx.recv().await {
            match message {
                StreamMessage::Event(event) => {
                    let mut events = vec![event];
                    let mut terminal = None;
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            StreamMessage::Event(event) => events.push(event),
                            other => {
                                terminal = Some(other);
                                break;
                            }
                        }
                    }
                    for event in &events {
                        if matches!(
                            event,
                            crate::domain::types::MessageStreamEvent::ContentBlockStart { .. }
                        ) {
                            received_content = true;
                        }
                        if let crate::domain::types::MessageStreamEvent::MessageDelta {
                            stop_reason,
                            title,
                            ..
                        } = event
                            && matches!(stop_reason, StopReason::EndTurn | StopReason::MaxTokens)
                                && let Some(title) =
                                    title.as_deref().map(str::trim).filter(|t| !t.is_empty())
                                    && title_allowed
                                        && !cancel.is_cancelled()
                                        && !self.importing_history.with(|busy| *busy)
                                    {
                                        let empty = self.session_title_is_empty(session_id);
                                        if empty {
                                            self.update_session(session_id, |session| {
                                                if session.title.is_empty() {
                                                    session.title = title.to_owned();
                                                }
                                            });
                                            self.title_requests.with(|requests| {
                                                requests.remove(session_id);
                                            });
                                        }
                                    }
                        apply_event(reply, event, now_ms(), &mut block_indexes);
                    }
                    if first_flush || last_flush.elapsed() >= Duration::from_millis(32) {
                        self.replace_reply(session_id, reply);
                        last_flush = Instant::now();
                        first_flush = false;
                    }
                    if let Some(terminal) = terminal {
                        outcome = match terminal {
                            StreamMessage::Done => AttemptOutcome::Done,
                            StreamMessage::Cancelled => AttemptOutcome::Cancelled,
                            StreamMessage::Failed(error) => AttemptOutcome::Failed {
                                error,
                                received_content,
                            },
                            StreamMessage::Event(_) => unreachable!(),
                        };
                        break;
                    }
                }
                StreamMessage::Done => {
                    outcome = AttemptOutcome::Done;
                    break;
                }
                StreamMessage::Cancelled => {
                    outcome = AttemptOutcome::Cancelled;
                    break;
                }
                StreamMessage::Failed(error) => {
                    outcome = AttemptOutcome::Failed {
                        error,
                        received_content,
                    };
                    break;
                }
            }
        }
        let _ = worker.await;
        self.replace_reply(session_id, reply);
        outcome
    }

    async fn prepare_files(
        self,
        session_id: &str,
        mut request: ReplyRequest,
        cancel: &CancelToken,
    ) -> Result<Option<ReplyRequest>, ApiError> {
        let settings = self.settings_snapshot();
        let origin = settings.api_origin.clone();
        let api_key = settings.api_key().to_owned();
        let storage = self.storage.get();
        let question_files = request.question.files.clone();
        let mut updates: HashMap<String, String> = HashMap::new();
        for file in &question_files {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            if file.server_id.is_some() {
                continue;
            }
            let load_id = file.id.clone();
            let storage_for_load = storage.clone();
            let loaded = blocking(move || storage_for_load.load_original(&load_id)).await;
            let Ok(Ok(Some(bytes))) = loaded else {
                continue;
            };
            let origin_for_task = origin.clone();
            let key_for_task = api_key.clone();
            let name = file.name.clone();
            let mime = file.mime_type.clone();
            let purpose = upload_purpose(&file.name, file.is_image).map(str::to_owned);
            let result = background(async move {
                upload_file(&origin_for_task, &key_for_task, &name, &mime, bytes, purpose.as_deref()).await
            })
            .await
            .map_err(|_| ApiError::network("upload task failed"))?;
            match result {
                Ok(uploaded) => {
                    updates.insert(file.id.clone(), uploaded.id);
                }
                Err(error) => return Err(error),
            }
        }
        if !updates.is_empty() {
            self.apply_server_ids(session_id, &updates);
            request = refresh_request(self, session_id, &request);
        }
        // Best-effort re-upload for imported history images.
        let mut pending = Vec::new();
        for (user, _) in get_context_rounds(&request.history).into_iter().rev() {
            for file in &user.files {
                if file.server_id.is_none() && !pending.iter().any(|f: &FileAttachment| f.id == file.id) {
                    pending.push(file.clone());
                }
            }
        }
        let mut reupload_changed = false;
        for file in pending {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            let load_id = file.id.clone();
            let storage_for_load = storage.clone();
            let loaded = blocking(move || storage_for_load.load_original(&load_id)).await;
            let Ok(Ok(Some(bytes))) = loaded else {
                continue;
            };
            let origin_for_task = origin.clone();
            let key_for_task = api_key.clone();
            let name = file.name.clone();
            let mime = file.mime_type.clone();
            let purpose = upload_purpose(&file.name, file.is_image).map(str::to_owned);
            let result = background(async move {
                upload_file(&origin_for_task, &key_for_task, &name, &mime, bytes, purpose.as_deref()).await
            })
            .await;
            if let Ok(Ok(uploaded)) = result {
                self.apply_server_ids(session_id, &HashMap::from([(file.id, uploaded.id)]));
                reupload_changed = true;
            }
        }
        if cancel.is_cancelled() {
            return Ok(None);
        }
        if reupload_changed {
            request = refresh_request(self, session_id, &request);
        }
        Ok(Some(request))
    }

    fn apply_server_ids(self, session_id: &str, updates: &HashMap<String, String>) {
        if updates.is_empty() {
            return;
        }
        self.update_session(session_id, |session| {
            for message in &mut session.messages {
                if let Message::User(user) = message {
                    for file in &mut user.files {
                        if let Some(server_id) = updates.get(&file.id) {
                            file.server_id = Some(server_id.clone());
                            file.image_size_checked = file.is_image;
                        }
                    }
                }
            }
        });
        self.persist_session_by_id(session_id);
    }

    fn reupload_invalidated_files(
        self,
        session_id: &str,
        request: &ReplyRequest,
        error: &ApiError,
    ) -> bool {
        let Some(_) = get_file_error_code(error) else {
            return false;
        };
        let mentioned = extract_file_ids(&error.message);
        let targets: HashSet<String> = if !mentioned.is_empty() {
            mentioned.into_iter().collect()
        } else {
            let mut ids = HashSet::new();
            for file in &request.question.files {
                if let Some(id) = &file.server_id {
                    ids.insert(id.clone());
                }
            }
            for (user, _) in get_context_rounds(&request.history) {
                for file in &user.files {
                    if let Some(id) = &file.server_id {
                        ids.insert(id.clone());
                    }
                }
            }
            ids
        };
        if targets.is_empty() {
            return false;
        }
        let mut changed = false;
        self.update_session(session_id, |session| {
            for message in &mut session.messages {
                if let Message::User(user) = message {
                    for file in &mut user.files {
                        if file
                            .server_id
                            .as_ref()
                            .is_some_and(|server_id| targets.contains(server_id))
                        {
                            file.server_id = None;
                            file.image_size_checked = false;
                            changed = true;
                        }
                    }
                }
            }
        });
        if changed {
            self.persist_session_by_id(session_id);
        }
        changed
    }

}

enum AttemptOutcome {
    Done,
    Cancelled,
    Failed {
        error: ApiError,
        received_content: bool,
    },
}

struct StreamAttempt {
    origin: String,
    api_key: String,
    body: Value,
    cancel: CancelToken,
    title_allowed: bool,
}

fn refresh_request(store: AppStore, session_id: &str, request: &ReplyRequest) -> ReplyRequest {
    let (history, question) = store.cache.with_untracked(|cache| {
        let Some(session) = cache.get(session_id) else {
            return (request.history.clone(), request.question.clone());
        };
        let mut wanted: HashSet<&str> = HashSet::with_capacity(request.history.len() + 1);
        for message in &request.history {
            wanted.insert(message.id());
        }
        wanted.insert(request.question.id.as_str());
        let by_id: HashMap<&str, &Message> = session
            .messages
            .iter()
            .filter(|message| wanted.contains(message.id()))
            .map(|message| (message.id(), message))
            .collect();
        let history = request
            .history
            .iter()
            .map(|message| {
                by_id
                    .get(message.id())
                    .map(|message| (*message).clone())
                    .unwrap_or_else(|| message.clone())
            })
            .collect();
        let question = by_id
            .get(request.question.id.as_str())
            .and_then(|message| message.as_user().cloned())
            .unwrap_or_else(|| request.question.clone());
        (history, question)
    });
    ReplyRequest {
        history,
        question,
        prefix: request.prefix.clone(),
    }
}

async fn wait_cancel(cancel: &CancelToken, duration: Duration) -> bool {
    tokio::select! {
        _ = cancel.cancelled() => true,
        _ = nsh_core::element::timer(duration) => cancel.is_cancelled(),
    }
}

fn build_stream_body(
    locale: nsh_core::platform::Locale,
    model: ChatModel,
    thinking: bool,
    thinking_effort: ThinkingEffort,
    search: bool,
    messages: Vec<Value>,
    title_allowed: bool,
) -> Value {
    let mut tools = vec![json!({ "type": "deepseek_read_url", "name": "deepseek_read_url" })];
    if search {
        tools.push(json!({ "type": "deepseek_web_search", "name": "deepseek_web_search" }));
    }
    let mut body = json!({
        "model": model.as_str(),
        "system": crate::translate(locale, "system.prompt"),
        "messages": messages,
        "thinking": { "type": if thinking { "enabled" } else { "disabled" } },
        "safety_check": { "level": "high" },
        "tools": tools,
    });
    if thinking {
        body["output_config"] = json!({ "effort": thinking_effort.as_str() });
    }
    if title_allowed {
        body["title"] = json!({ "enabled": true });
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::platform::Locale;

    #[test]
    fn builds_message_request_body() {
        let messages = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})];
        let body = build_stream_body(
            Locale::EN_US,
            ChatModel::DeepseekFlash,
            true,
            ThinkingEffort::Max,
            false,
            messages.clone(),
            false,
        );
        assert_eq!(body["model"], "deepseek-flash");
        assert_eq!(body["system"], crate::translate(Locale::EN_US, "system.prompt"));
        assert_eq!(body["messages"], json!(messages));
        assert_eq!(body["thinking"], json!({"type": "enabled"}));
        assert_eq!(body["output_config"], json!({"effort": "max"}));
        assert_eq!(body["safety_check"], json!({"level": "high"}));
        assert_eq!(
            body["tools"],
            json!([{"type": "deepseek_read_url", "name": "deepseek_read_url"}])
        );
        assert!(body.get("title").is_none());
    }

    #[test]
    fn adds_search_tools_and_optional_title() {
        let locale = crate::domain::settings::zh_cn();
        let body = build_stream_body(
            locale,
            ChatModel::DeepseekV4Pro,
            false,
            ThinkingEffort::High,
            true,
            Vec::new(),
            true,
        );
        assert_eq!(body["model"], "deepseek-v4-pro");
        assert_eq!(body["system"], crate::translate(locale, "system.prompt"));
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
        assert!(body.get("output_config").is_none());
        assert_eq!(
            body["tools"],
            json!([
                {"type": "deepseek_read_url", "name": "deepseek_read_url"},
                {"type": "deepseek_web_search", "name": "deepseek_web_search"}
            ])
        );
        assert_eq!(body["title"], json!({"enabled": true}));
    }
}

