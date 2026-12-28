use std::time::Duration;

use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use super::{AppStore, ReadAloudState, ReadAloudStatus, ToastKind, VoiceInputStatus};
use crate::api::client::CancelToken;
use crate::api::error::{ApiCondition, ApiError, classify_api_error};
use crate::api::speech;
use crate::domain::types::ApiErrorKind;
use crate::platform::audio::{AudioError, PcmPlayer, RecorderHandle};

const VOICE_POLL_INTERVAL_MS: u64 = 50;

enum TtsMessage {
    Chunk(Vec<u8>),
    Done,
    Failed(ApiError),
}

impl AppStore {
    pub fn set_composer_selection(&self, key: &str, start: u32, end: u32) {
        self.selections.with(|selections| {
            let entry = selections.entry(key.to_owned()).or_insert((start, end));
            *entry = (start, end);
        });
    }

    pub(super) fn insert_transcript(self, key: &str, transcript: &str) {
        let text = self.draft_for(key).text;
        let length = text.encode_utf16().count() as u32;
        let stored = self.selections.with(|selections| selections.get(key).copied());
        let (start, end) = stored.unwrap_or((length, length));
        let start = start.min(length);
        let end = end.min(length).max(start);
        let start_byte = byte_index_from_utf16(&text, start);
        let end_byte = byte_index_from_utf16(&text, end);
        let mut next = String::with_capacity(text.len() + transcript.len());
        next.push_str(&text[..start_byte]);
        next.push_str(transcript);
        next.push_str(&text[end_byte..]);
        let caret = start + transcript.encode_utf16().count() as u32;
        self.selections.with(|selections| {
            selections.insert(key.to_owned(), (caret, caret));
        });
        self.set_draft_text(key, next);
    }

    pub fn toggle_voice_input(self, key: &str) {
        match self.voice_status.get() {
            VoiceInputStatus::Recording => self.finish_voice_input(),
            VoiceInputStatus::Transcribing => self.cancel_voice_input(),
            VoiceInputStatus::Idle => {
                if self.importing_history.with(|busy| *busy) {
                    return;
                }
                if !self.ensure_api_key() {
                    return;
                }
                self.start_voice_input(key);
            }
        }
    }

    fn start_voice_input(self, key: &str) {
        let op = self.voice_op.with(|op| {
            *op += 1;
            *op
        });
        self.voice_key.with(|stored| *stored = key.to_owned());
        self.voice_status.set(VoiceInputStatus::Recording);
        self.voice_seconds.set(0);
        self.spawn_task(async move {
            if crate::platform::ensure_microphone_permission().await.is_err() {
                if self.voice_op.with(|current| *current) == op {
                    self.voice_status.set(VoiceInputStatus::Idle);
                    self.toast_key("voice.input.permission.denied");
                }
                return;
            }
            let started = blocking(RecorderHandle::start).await;
            if self.voice_op.with(|current| *current) != op {
                if let Ok(Ok(handle)) = started {
                    let _ = blocking(move || handle.cancel()).await;
                }
                return;
            }
            match started {
                Ok(Ok(handle)) => {
                    if self.voice_status.get() != VoiceInputStatus::Recording {
                        let _ = blocking(move || handle.cancel()).await;
                        return;
                    }
                    self.recorder.with(|slot| *slot = Some(handle));
                    self.spawn_voice_monitor(op);
                }
                Ok(Err(error)) => {
                    self.voice_status.set(VoiceInputStatus::Idle);
                    self.toast_key(voice_error_key(&error));
                }
                Err(_) => {
                    self.voice_status.set(VoiceInputStatus::Idle);
                    self.toast_key("voice.input.failed");
                }
            }
        });
    }

    fn spawn_voice_monitor(self, op: u64) {
        self.spawn_task(async move {
            loop {
                if self.voice_op.with(|current| *current) != op
                    || self.voice_status.get() != VoiceInputStatus::Recording
                {
                    break;
                }
                let snapshot = self.recorder.with(|slot| {
                    slot.as_ref().map(|handle| {
                        (
                            handle.limit_reached(),
                            handle.elapsed_seconds(),
                            handle.error(),
                        )
                    })
                });
                let Some((limit, seconds, error)) = snapshot else {
                    break;
                };
                if error.is_some() {
                    self.cancel_voice_input();
                    self.toast_key("voice.input.failed");
                    break;
                }
                if self.voice_seconds.get_untracked() != seconds {
                    self.voice_seconds.set(seconds);
                }
                if limit {
                    self.toast_key("voice.input.limit.reached");
                    self.finish_voice_input();
                    break;
                }
                timer(Duration::from_millis(VOICE_POLL_INTERVAL_MS)).await;
            }
        });
    }

    pub fn cancel_voice_input(self) {
        self.voice_op.with(|op| {
            *op += 1;
        });
        if let Some(cancel) = self.voice_transcribe_cancel.with(|slot| slot.take()) {
            cancel.cancel();
        }
        let recorder = self.recorder.with(|slot| slot.take());
        if let Some(handle) = recorder {
            self.spawn_task(async move {
                let _ = blocking(move || handle.cancel()).await;
            });
        }
        self.voice_status.set(VoiceInputStatus::Idle);
        self.voice_seconds.set(0);
    }

    fn finish_voice_input(self) {
        if self.voice_status.get() != VoiceInputStatus::Recording {
            return;
        }
        let op = self.voice_op.with(|current| *current);
        let key = self.voice_key.with(|key| key.clone());
        let recorder = self.recorder.with(|slot| slot.take());
        self.voice_status.set(VoiceInputStatus::Transcribing);
        self.voice_seconds.set(0);
        self.spawn_task(async move {
            let wav: Option<Vec<u8>> = match recorder {
                Some(handle) => blocking(move || handle.stop().map(|audio| audio.into_wav()))
                    .await
                    .unwrap_or_default(),
                None => None,
            };
            if self.voice_op.with(|current| *current) != op {
                return;
            }
            let Some(wav) = wav else {
                self.voice_status.set(VoiceInputStatus::Idle);
                return;
            };
            let cancel = CancelToken::new();
            self.voice_transcribe_cancel
                .with(|slot| *slot = Some(cancel.clone()));
            let settings = self.settings_snapshot();
            let origin = settings.api_origin.clone();
            let api_key = settings.api_key().to_owned();
            let result = background(async move {
                speech::transcribe_with_cancel(&origin, &api_key, wav, &cancel).await
            })
            .await;
            if self.voice_op.with(|current| *current) != op {
                return;
            }
            self.voice_transcribe_cancel.with(|slot| *slot = None);
            self.voice_status.set(VoiceInputStatus::Idle);
            match result {
                Ok(Ok(text)) => {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        self.toast_key("voice.input.empty");
                    } else {
                        self.insert_transcript(&key, trimmed);
                    }
                }
                Ok(Err(_)) | Err(_) => self.toast_key("voice.input.failed"),
            }
        });
    }

    pub fn toggle_read_aloud(self, message_id: &str, text: String) {
        let is_current = self.read_aloud.with(|state| {
            state.status != ReadAloudStatus::Idle
                && state.message_id.as_deref() == Some(message_id)
        });
        self.stop_read_aloud();
        if is_current {
            return;
        }
        let id = message_id.to_owned();
        let op = self.read_op.with(|op| *op);
        let cancel = CancelToken::new();
        self.read_cancel.with(|slot| *slot = Some(cancel.clone()));
        self.read_aloud.set(ReadAloudState {
            message_id: Some(id.clone()),
            status: ReadAloudStatus::Loading,
        });
        let settings = self.settings_snapshot();
        let origin = settings.api_origin.clone();
        let api_key = settings.api_key().to_owned();
        let voice = settings.tts_voice;
        self.spawn_task(async move {
            let started = blocking(PcmPlayer::start).await;
            if self.read_op.with(|current| *current) != op {
                if let Ok(Ok(player)) = started {
                    drop(player);
                }
                return;
            }
            let player = match started {
                Ok(Ok(player)) => player,
                Ok(Err(_)) | Err(_) => {
                    self.read_cancel.with(|slot| *slot = None);
                    self.read_aloud.set(ReadAloudState::default());
                    self.toast_key("voice.unavailable");
                    return;
                }
            };
            self.player.with(|slot| *slot = Some(player));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<TtsMessage>();
            let cancel_for_worker = cancel.clone();
            let worker = background(async move {
                let chunk_tx = tx.clone();
                let result = speech::synthesize_stream(
                    &origin,
                    &api_key,
                    &text,
                    voice,
                    &cancel_for_worker,
                    move |chunk| {
                        let _ = chunk_tx.send(TtsMessage::Chunk(chunk.to_vec()));
                    },
                )
                .await;
                let _ = tx.send(match result {
                    Ok(()) => TtsMessage::Done,
                    Err(error) => TtsMessage::Failed(error),
                });
            });
            let mut failure = None;
            loop {
                if self.read_op.with(|current| *current) != op {
                    return;
                }
                let Some(message) = rx.recv().await else {
                    break;
                };
                match message {
                    TtsMessage::Chunk(bytes) => {
                        if self.read_op.with(|current| *current) != op {
                            return;
                        }
                        let pushed = self
                            .player
                            .with(|slot| slot.as_ref().map(|player| player.push_pcm(&bytes)))
                            .is_some();
                        if pushed {
                            self.read_aloud.update(|state| {
                                if state.message_id.as_deref() == Some(id.as_str())
                                    && state.status == ReadAloudStatus::Loading
                                {
                                    state.status = ReadAloudStatus::Playing;
                                }
                            });
                        }
                    }
                    TtsMessage::Done => {
                        self.player.with(|slot| {
                            if let Some(player) = slot.as_ref() {
                                player.finish();
                            }
                        });
                        loop {
                            if self.read_op.with(|current| *current) != op {
                                return;
                            }
                            let finished = self
                                .player
                                .with(|slot| {
                                    slot.as_ref().map(PcmPlayer::is_finished).unwrap_or(true)
                                });
                            if finished {
                                break;
                            }
                            timer(Duration::from_millis(40)).await;
                        }
                        break;
                    }
                    TtsMessage::Failed(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            let _ = worker.await;
            if self.read_op.with(|current| *current) != op {
                return;
            }
            self.player.with(|slot| {
                let _ = slot.take();
            });
            self.read_cancel.with(|slot| *slot = None);
            self.read_aloud.set(ReadAloudState::default());
            if let Some(error) = failure {
                let text = describe_read_aloud_error(self.locale(), &error);
                self.show_toast(text, ToastKind::Error);
            }
        });
    }

    pub fn stop_read_aloud(self) {
        self.read_op.with(|op| {
            *op += 1;
        });
        if let Some(cancel) = self.read_cancel.with(|slot| slot.take()) {
            cancel.cancel();
        }
        self.player.with(|slot| {
            let _ = slot.take();
        });
        self.read_aloud.update(|state| {
            if *state != ReadAloudState::default() {
                *state = ReadAloudState::default();
            }
        });
    }
}

fn byte_index_from_utf16(text: &str, target: u32) -> usize {
    let mut units = 0u32;
    for (byte_index, ch) in text.char_indices() {
        if units >= target {
            return byte_index;
        }
        units += ch.len_utf16() as u32;
    }
    text.len()
}

fn voice_error_key(error: &AudioError) -> &'static str {
    match error {
        AudioError::PermissionDenied => "voice.input.permission.denied",
        AudioError::NoDevice => "voice.input.no.device",
        AudioError::Failed(_) => "voice.input.failed",
    }
}

fn describe_read_aloud_error(locale: Locale, error: &ApiError) -> String {
    if error.kind == ApiErrorKind::Protocol {
        return error.message.clone();
    }
    if error.status == Some(400) {
        return crate::translate(locale, "tts.unavailable").to_owned();
    }
    match classify_api_error(error) {
        ApiCondition::Unauthorized => crate::translate(locale, "api.key.invalid.retry").to_owned(),
        ApiCondition::InsufficientBalance => {
            crate::translate(locale, "insufficient.balance").to_owned()
        }
        ApiCondition::RateLimited => crate::translate(locale, "rate.limited").to_owned(),
        _ => crate::translate(locale, "tts.failed").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api_error(kind: ApiErrorKind, message: &str, status: Option<u16>) -> ApiError {
        ApiError {
            kind,
            message: message.to_owned(),
            status,
        }
    }

    #[test]
    fn maps_utf16_offsets_to_byte_offsets() {
        assert_eq!(byte_index_from_utf16("abc", 0), 0);
        assert_eq!(byte_index_from_utf16("abc", 2), 2);
        assert_eq!(byte_index_from_utf16("abc", 9), 3);
        assert_eq!(byte_index_from_utf16("a😀b", 1), 1);
        assert_eq!(byte_index_from_utf16("a😀b", 3), 5);
        assert_eq!(byte_index_from_utf16("a😀b", 4), 6);
        assert_eq!(byte_index_from_utf16("中文", 1), 3);
    }

    #[test]
    fn describes_read_aloud_errors() {
        let locale = Locale::EN_US;
        assert_eq!(
            describe_read_aloud_error(locale, &api_error(ApiErrorKind::Protocol, "bad", None)),
            "bad"
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(400, "")),
            "This answer cannot be read aloud right now"
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(401, "")),
            "Invalid API Key. Please change it and try again."
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(429, "")),
            "Too many requests. Please try again later."
        );
    }

    #[test]
    fn maps_microphone_errors_to_messages() {
        assert_eq!(
            voice_error_key(&AudioError::PermissionDenied),
            "voice.input.permission.denied"
        );
        assert_eq!(
            voice_error_key(&AudioError::NoDevice),
            "voice.input.no.device"
        );
        assert_eq!(
            voice_error_key(&AudioError::Failed("other".into())),
            "voice.input.failed"
        );
    }

    #[test]
    fn describes_remaining_read_aloud_errors() {
        let locale = Locale::EN_US;
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(400, "")),
            crate::translate(locale, "tts.unavailable")
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(402, "")),
            crate::translate(locale, "insufficient.balance")
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::http(500, "")),
            crate::translate(locale, "tts.failed")
        );
        assert_eq!(
            describe_read_aloud_error(locale, &ApiError::network("offline")),
            crate::translate(locale, "tts.failed")
        );
    }
}
