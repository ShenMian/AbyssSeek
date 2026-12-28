use super::{
    AppStore, FlightRect, QueuedMessage, ReplyRequest, SendFlight, UploadTask, VoiceInputStatus,
};
use crate::domain::branches::{
    append_branch_in_place, get_visible_messages, replace_assistant_reply,
    select_version_in_place, show_message_path_in_place,
};
use crate::domain::reply::can_continue_reply;
use crate::domain::types::{
    AssistantMessage, DEFAULT_MODEL, FileAttachment, Message, ReplyStatus, Session,
    UserMessage, create_id, now_ms,
};
use crate::storage::db::{Draft, DraftAttachment};

impl AppStore {
    fn create_reply(self) -> AssistantMessage {
        let settings = self.settings_snapshot();
        AssistantMessage {
            id: create_id(),
            created_at: now_ms(),
            model: Some(DEFAULT_MODEL),
            thinking: Some(settings.thinking),
            search: Some(settings.search),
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

    fn extract_ready_draft(
        self,
        key: &str,
    ) -> Option<(String, Vec<DraftAttachment>, Vec<FileAttachment>)> {
        if !self.draft_ready(key) {
            return None;
        }
        let draft = self.draft_for(key);
        let text = draft.text.trim().to_owned();
        let mut files = Vec::new();
        for attachment in &draft.attachments {
            let Some(UploadTask::Ready(server_id)) = self.upload_task(&attachment.id) else {
                return None;
            };
            files.push(FileAttachment {
                id: attachment.id.clone(),
                server_id: Some(server_id),
                image_size_checked: attachment.is_image,
                name: attachment.name.clone(),
                size: attachment.size,
                is_image: attachment.is_image,
                mime_type: attachment.mime_type.clone(),
            });
        }
        if text.is_empty() && files.is_empty() {
            return None;
        }
        Some((text, draft.attachments, files))
    }

    fn clear_draft(self, key: &str) {
        self.set_draft(key, Draft::default());
        self.selections.with(|selections| {
            selections.insert(key.to_owned(), (0, 0));
        });
        self.persist_draft_now(key.to_owned());
    }

    pub(super) fn dispatch_user_message(
        self,
        session_id: &str,
        text: String,
        files: Vec<FileAttachment>,
        source: Option<FlightRect>,
    ) -> bool {
        let Some(history) = self.visible_messages_untracked(session_id) else {
            return false;
        };
        let now = now_ms();
        let flight_text = text.clone();
        let parent_id = history.last().map(|m| m.id().to_owned());
        let question = UserMessage {
            id: create_id(),
            created_at: now,
            content: text,
            files,
            parent_id: None,
            selected_child_id: None,
        };
        let reply = self.create_reply();
        let reply_snapshot = reply.clone();
        let question_snapshot = question.clone();
        self.update_session(session_id, |session| {
            append_branch_in_place(
                session,
                parent_id.as_deref(),
                vec![Message::User(question), Message::Assistant(reply)],
            );
            session.updated_at = now;
        });
        self.bump_branch_revision();
        self.persist_session_by_id(session_id);
        let source = source.filter(|_| {
            !flight_text.is_empty()
                && crate::ui::theme::motion_allowed()
                && !crate::ui::theme::is_terminal()
        });
        if let Some(from) = source {
            let token = self.send_flight_counter.with(|counter| {
                *counter = counter.wrapping_add(1);
                *counter
            });
            self.send_flight_target.set(None);
            self.send_flight.set(Some(SendFlight {
                token,
                session_id: session_id.to_owned(),
                message_id: question_snapshot.id.clone(),
                text: flight_text,
                from,
            }));
        } else {
            self.cancel_send_flight();
        }
        self.stream_reply(
            session_id,
            reply_snapshot,
            ReplyRequest {
                history,
                question: question_snapshot,
                prefix: None,
            },
        );
        true
    }

    pub(super) fn dispatch_queued_message(self, session_id: &str, item: QueuedMessage) -> bool {
        self.dispatch_user_message(session_id, item.text, item.files, None)
    }

    /// Sends the draft for `key` (empty key = new chat); `source` is the
    /// composer frame the sent bubble flies out of, when known.
    pub fn send_message(self, key: &str, source: Option<FlightRect>) -> bool {
        if self.importing_history.with(|busy| *busy) || !self.ready.with(|ready| *ready) {
            return false;
        }
        if self.voice_status.with(|status| *status != VoiceInputStatus::Idle) {
            return false;
        }
        if !self.ensure_api_key() {
            return false;
        }
        let target_session = if key.is_empty() {
            None
        } else {
            Some(key.to_owned())
        };
        if let Some(id) = &target_session
            && self.is_streaming(id)
        {
            return false;
        }
        let Some((text, _, files)) = self.extract_ready_draft(key) else {
            return false;
        };
        self.stop_read_aloud();
        let now = now_ms();
        let session_id = if let Some(id) = target_session {
            if !self.session_allows_new_reply(&id) {
                return false;
            }
            id
        } else {
            let session = Session::new(create_id(), now);
            let id = session.id.clone();
            self.put_session(session);
            self.active_id.set(Some(id.clone()));
            id
        };
        self.clear_draft(key);
        self.dispatch_user_message(&session_id, text, files, source)
    }

    /// Enqueues the current draft for `key` to run after the active reply ends.
    pub fn enqueue_message(self, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        if self.importing_history.with(|busy| *busy) || !self.ready.with(|ready| *ready) {
            return false;
        }
        if self.voice_status.with(|status| *status != VoiceInputStatus::Idle) {
            return false;
        }
        if !self.ensure_api_key() {
            return false;
        }
        if !self.session_allows_new_reply(key) {
            return false;
        }
        let Some((text, attachments, files)) = self.extract_ready_draft(key) else {
            return false;
        };
        let item = QueuedMessage {
            id: create_id(),
            text,
            attachments,
            files,
            created_at: now_ms(),
        };
        self.queues.update(|queues| {
            queues.entry(key.to_owned()).or_default().push(item);
        });
        self.clear_draft(key);
        true
    }

    pub fn queue_for(self, session_id: &str) -> Vec<QueuedMessage> {
        self.queues
            .with(|queues| queues.get(session_id).cloned().unwrap_or_default())
    }

    pub(super) fn pop_front_queued_message(self, session_id: &str) -> Option<QueuedMessage> {
        let mut popped = None;
        self.queues.update(|queues| {
            if let Some(items) = queues.get_mut(session_id)
                && !items.is_empty()
            {
                popped = Some(items.remove(0));
                if items.is_empty() {
                    queues.remove(session_id);
                }
            }
        });
        popped
    }

    pub fn remove_queued_message(self, session_id: &str, item_id: &str) -> Option<QueuedMessage> {
        let mut removed = None;
        self.queues.update(|queues| {
            if let Some(items) = queues.get_mut(session_id)
                && let Some(pos) = items.iter().position(|item| item.id == item_id)
            {
                removed = Some(items.remove(pos));
                if items.is_empty() {
                    queues.remove(session_id);
                }
            }
        });
        removed
    }

    pub fn move_queued_message(self, session_id: &str, item_id: &str, target_index: usize) {
        self.queues.update(|queues| {
            let Some(items) = queues.get_mut(session_id) else {
                return;
            };
            let Some(from) = items.iter().position(|item| item.id == item_id) else {
                return;
            };
            let to = target_index.min(items.len().saturating_sub(1));
            if from == to {
                return;
            }
            let item = items.remove(from);
            items.insert(to, item);
        });
    }

    pub fn edit_queued_message(self, session_id: &str, item_id: &str) -> bool {
        let Some(item) = self.remove_queued_message(session_id, item_id) else {
            return false;
        };
        let mut draft = self.draft_for(session_id);
        if draft.text.trim().is_empty() {
            draft.text = item.text;
        } else if !item.text.is_empty() {
            draft.text = format!("{}\n{}", item.text, draft.text);
        }
        for attachment in item.attachments {
            if !draft.attachments.iter().any(|existing| existing.id == attachment.id) {
                draft.attachments.push(attachment);
            }
        }
        self.set_draft(session_id, draft);
        self.persist_draft_now(session_id.to_owned());
        true
    }

    pub fn set_send_flight_target(self, token: u64, rect: FlightRect) {
        let next = Some((token, rect));
        if self.send_flight_target.with_untracked(|current| *current) != next {
            self.send_flight_target.set(next);
        }
    }

    pub fn finish_send_flight(self, token: u64) {
        if self
            .send_flight
            .with_untracked(|flight| flight.as_ref().is_some_and(|flight| flight.token == token))
        {
            self.cancel_send_flight();
        }
    }

    pub fn cancel_send_flight(self) {
        if self.send_flight.with_untracked(Option::is_some) {
            self.send_flight.set(None);
        }
        if self.send_flight_target.with_untracked(Option::is_some) {
            self.send_flight_target.set(None);
        }
    }

    pub fn stop_reply(self, session_id: &str) {
        self.stop_read_aloud();
        self.cancels.with(|cancels| {
            if let Some(token) = cancels.get(session_id) {
                token.cancel();
            }
        });
    }

    pub fn regenerate_reply(self, session_id: &str, message_id: &str) {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(session_id) {
            return;
        }
        self.stop_read_aloud();
        let Some(session) = self.session_by_id(session_id) else {
            return;
        };
        let path = get_visible_messages(&session);
        let Some(index) = path.iter().position(|m| m.id() == message_id) else {
            return;
        };
        let Some(question) = path.get(index.wrapping_sub(1)).and_then(|m| m.as_user()).cloned() else {
            return;
        };
        if path.get(index).and_then(|m| m.as_assistant()).is_none() || index == 0 {
            return;
        }
        let history = path[..index - 1].to_vec();
        let reply = self.create_reply();
        let reply_snapshot = reply.clone();
        self.update_session(session_id, |session| {
            append_branch_in_place(
                session,
                Some(&question.id),
                vec![Message::Assistant(reply)],
            );
            session.updated_at = now_ms();
        });
        self.bump_branch_revision();
        self.persist_session_by_id(session_id);
        self.stream_reply(
            session_id,
            reply_snapshot,
            ReplyRequest {
                history,
                question,
                prefix: None,
            },
        );
    }

    pub fn edit_message(self, session_id: &str, message_id: &str, content: &str) -> bool {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(session_id) {
            return false;
        }
        self.stop_read_aloud();
        let Some(session) = self.session_by_id(session_id) else {
            return false;
        };
        let path = get_visible_messages(&session);
        let Some(index) = path.iter().position(|m| m.id() == message_id) else {
            return false;
        };
        let Some(previous) = path[index].as_user().cloned() else {
            return false;
        };
        let text = content.trim().to_owned();
        if text.is_empty() && previous.files.is_empty() {
            return false;
        }
        let question = UserMessage {
            id: create_id(),
            created_at: now_ms(),
            content: text,
            files: previous.files,
            parent_id: None,
            selected_child_id: None,
        };
        let history = path[..index].to_vec();
        let parent_id = path.get(index.wrapping_sub(1)).map(|m| m.id().to_owned());
        let reply = self.create_reply();
        let reply_snapshot = reply.clone();
        let question_snapshot = question.clone();
        self.update_session(session_id, |session| {
            append_branch_in_place(
                session,
                parent_id.as_deref(),
                vec![Message::User(question), Message::Assistant(reply)],
            );
            session.updated_at = now_ms();
        });
        self.bump_branch_revision();
        self.persist_session_by_id(session_id);
        self.stream_reply(
            session_id,
            reply_snapshot,
            ReplyRequest {
                history,
                question: question_snapshot,
                prefix: None,
            },
        );
        true
    }

    pub fn select_message_version(self, session_id: &str, message_id: &str) {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(session_id) {
            return;
        }
        let mut changed = false;
        self.update_session(session_id, |session| {
            changed = select_version_in_place(session, message_id);
        });
        if changed {
            self.bump_branch_revision();
            self.persist_session_by_id(session_id);
            if let Some(session) = self.session_by_id_untracked(session_id) {
                self.load_session_previews(&session);
            }
        }
    }

    pub fn reveal_message(self, session_id: &str, message_id: &str) -> bool {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(session_id) {
            return false;
        }
        let exists = self.cache.with(|cache| {
            cache.get(session_id).is_some_and(|session| {
                session.messages.iter().any(|message| message.id() == message_id)
            })
        });
        if !exists {
            return false;
        }
        let mut changed = false;
        self.update_session(session_id, |target| {
            changed = show_message_path_in_place(target, message_id);
        });
        if changed {
            self.bump_branch_revision();
            self.persist_session_by_id(session_id);
            if let Some(session) = self.session_by_id_untracked(session_id) {
                self.load_session_previews(&session);
            }
        }
        true
    }

    pub fn continue_reply(self, session_id: &str, message_id: &str) {
        if self.importing_history.with(|busy| *busy) || self.is_streaming(session_id) {
            return;
        }
        self.stop_read_aloud();
        let Some(session) = self.session_by_id(session_id) else {
            return;
        };
        let path = get_visible_messages(&session);
        if path.len() < 2 {
            return;
        }
        let Some(question) = path[path.len() - 2].as_user().cloned() else {
            return;
        };
        let Some(previous) = path[path.len() - 1].as_assistant().cloned() else {
            return;
        };
        if previous.id != message_id || !can_continue_reply(&previous) {
            return;
        }
        let settings = self.settings_snapshot();
        let reply = AssistantMessage {
            model: previous.model.or(Some(DEFAULT_MODEL)),
            thinking: previous.thinking.or(Some(settings.thinking)),
            search: previous.search.or(Some(settings.search)),
            status: ReplyStatus::Pending,
            stop_reason: None,
            stop_details: None,
            error: None,
            ..previous.clone()
        };
        let reply_snapshot = reply.clone();
        let history = path[..path.len() - 2].to_vec();
        self.update_session(session_id, |session| {
            replace_assistant_reply(session, reply.clone());
            session.updated_at = now_ms();
        });
        self.persist_session_by_id(session_id);
        self.stream_reply(
            session_id,
            reply_snapshot,
            ReplyRequest {
                history,
                question,
                prefix: Some(previous),
            },
        );
    }

    pub(super) fn replace_reply(self, session_id: &str, reply: &AssistantMessage) {
        let reply = reply.clone();
        self.update_session(session_id, move |session| {
            replace_assistant_reply(session, reply);
        });
    }
}
