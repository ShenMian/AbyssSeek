use std::sync::{Arc, OnceLock};

use futures_util::StreamExt;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ApiError;
use super::protocol::{error_message, read_message_event};
use super::sse::{ServerSentEvent, SseStream};
use crate::domain::types::{ApiErrorKind, ContentBlockDelta, MessageStreamEvent, OutputBlockStart};

pub const FILES_BETA: &str = "files-api-2025-04-14";

#[derive(Clone)]
pub struct CancelToken {
    sender: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        let (sender, _) = tokio::sync::watch::channel(false);
        Self {
            sender: Arc::new(sender),
        }
    }

    pub fn cancel(&self) {
        let _ = self.sender.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.sender.borrow()
    }

    pub async fn cancelled(&self) {
        let mut rx = self.sender.subscribe();
        if *rx.borrow_and_update() {
            return;
        }
        let _ = rx.wait_for(|cancelled| *cancelled).await;
    }
}

#[derive(Clone, Debug)]
pub enum StreamMessage {
    Event(MessageStreamEvent),
    Done,
    Cancelled,
    Failed(ApiError),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileObject {
    pub id: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub mime_type: String,
}

pub(crate) fn http_client() -> Result<reqwest::Client, ApiError> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(120))
            .user_agent("abyssseek-native/0.1")
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client.clone()),
        Err(message) => Err(ApiError::network(message.clone())),
    }
}

fn client() -> Result<reqwest::Client, ApiError> {
    http_client()
}

pub(super) async fn read_error_response(response: reqwest::Response, kind: ApiErrorKind) -> ApiError {
    let status = response.status().as_u16();
    let fallback = response
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_owned();
    let text = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| error_message(&value))
        .unwrap_or({
            if text.is_empty() {
                fallback
            } else {
                text
            }
        });
    let mut error = ApiError::http(status, message);
    error.kind = kind;
    error
}

pub(super) fn network_error(error: reqwest::Error) -> ApiError {
    if error.is_timeout() {
        ApiError::network("request timed out")
    } else if error.is_connect() {
        ApiError::network("could not connect to the API origin")
    } else if error.is_body() || error.is_decode() {
        ApiError::protocol(error.to_string())
    } else {
        ApiError::network(error.to_string())
    }
}

pub(super) fn stream_read_error(error: reqwest::Error) -> ApiError {
    let kind = if error.is_timeout() {
        ApiErrorKind::Network
    } else {
        ApiErrorKind::Interrupted
    };
    ApiError::new(kind, error.to_string())
}

fn has_file(body: &Value) -> bool {
    body.get("messages")
        .and_then(Value::as_array)
        .is_some_and(|messages| {
            messages.iter().any(|message| {
                message
                    .get("content")
                    .and_then(Value::as_array)
                    .is_some_and(|blocks| {
                        blocks.iter().any(|block| {
                            matches!(block.get("type").and_then(Value::as_str), Some("image" | "document"))
                        })
                    })
            })
        })
}

fn anthropic_headers(api_key: &str, beta: bool) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(api_key) {
        headers.insert("x-api-key", value);
    }
    if beta {
        headers.insert("anthropic-beta", HeaderValue::from_static(FILES_BETA));
    }
    headers
}

pub(super) fn bearer_headers(api_key: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&format!("Bearer {api_key}")) {
        headers.insert(AUTHORIZATION, value);
    }
    headers
}

/// Validates an API key through `GET /models`.
pub async fn verify_api_key(origin: &str, api_key: &str) -> Result<(), ApiError> {
    let request = client()?
        .get(format!("{origin}/models"))
        .timeout(std::time::Duration::from_secs(30))
        .headers(bearer_headers(api_key));
    let response = request.send().await.map_err(network_error)?;
    if !response.status().is_success() {
        return Err(read_error_response(response, ApiErrorKind::Http).await);
    }
    Ok(())
}

pub async fn upload_file(
    origin: &str,
    api_key: &str,
    name: &str,
    mime_type: &str,
    bytes: Vec<u8>,
    purpose: Option<&str>,
) -> Result<FileObject, ApiError> {
    let mut form = Form::new();
    if let Some(purpose) = purpose {
        form = form.text("purpose", purpose.to_owned());
    }
    let mut part = Part::bytes(bytes).file_name(name.to_owned());
    if !mime_type.is_empty() {
        part = part
            .mime_str(mime_type)
            .map_err(|error| ApiError::protocol(error.to_string()))?;
    }
    form = form.part("file", part);
    let request = client()?
        .post(format!("{origin}/anthropic/v1/files"))
        .headers(anthropic_headers(api_key, true))
        .multipart(form);
    let response = request.send().await.map_err(network_error)?;
    if !response.status().is_success() {
        return Err(read_error_response(response, ApiErrorKind::Http).await);
    }
    response
        .json::<FileObject>()
        .await
        .map_err(|error| ApiError::protocol(error.to_string()))
}

enum SseStep {
    Continue,
    Finished,
}

fn handle_sse_event(
    event: &ServerSentEvent,
    on_message: &mut impl FnMut(StreamMessage),
) -> SseStep {
    let parsed: Option<Value> = serde_json::from_str(&event.data).ok();
    if parsed.is_none() && event.event != "error" {
        return SseStep::Continue;
    }
    if let Some(value) = &parsed
        && let Some(message) = error_message(value) {
            on_message(StreamMessage::Failed(ApiError::stream(message)));
            return SseStep::Finished;
        }
    if event.event == "error" {
        let message = parsed
            .as_ref()
            .and_then(|value| value.get("message"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| event.data.clone());
        on_message(StreamMessage::Failed(ApiError::stream(message)));
        return SseStep::Finished;
    }
    let Some(value) = parsed else {
        return SseStep::Continue;
    };
    let Some(message_event) = read_message_event(&value) else {
        return SseStep::Continue;
    };
    let is_stop = matches!(message_event, MessageStreamEvent::MessageStop);
    on_message(StreamMessage::Event(message_event));
    if is_stop {
        on_message(StreamMessage::Done);
        return SseStep::Finished;
    }
    SseStep::Continue
}

/// Sends a streaming Messages request and reports decoded events until completion,
/// cancellation, or failure.
pub async fn stream_message(
    origin: &str,
    api_key: &str,
    mut body: Value,
    cancel: &CancelToken,
    mut on_message: impl FnMut(StreamMessage),
) {
    if let Some(object) = body.as_object_mut() {
        object.insert("stream".to_owned(), Value::Bool(true));
    }
    let beta = has_file(&body);
    let mut headers = anthropic_headers(api_key, beta);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    let request = match client() {
        Ok(client) => client
            .post(format!("{origin}/anthropic/v1/messages"))
            .headers(headers)
            .json(&body)
            .send(),
        Err(error) => {
            on_message(StreamMessage::Failed(error));
            return;
        }
    };
    let response = tokio::select! {
        _ = cancel.cancelled() => {
            on_message(StreamMessage::Cancelled);
            return;
        }
        result = request => match result {
            Ok(response) => response,
            Err(error) => {
                if cancel.is_cancelled() {
                    on_message(StreamMessage::Cancelled);
                } else {
                    on_message(StreamMessage::Failed(network_error(error)));
                }
                return;
            }
        }
    };
    if !response.status().is_success() {
        let error = read_error_response(response, ApiErrorKind::Http).await;
        if cancel.is_cancelled() {
            on_message(StreamMessage::Cancelled);
        } else {
            on_message(StreamMessage::Failed(error));
        }
        return;
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.contains("text/event-stream") {
        let error = read_error_response(response, ApiErrorKind::Protocol).await;
        on_message(StreamMessage::Failed(error));
        return;
    }
    let mut stream = response.bytes_stream();
    let mut sse = SseStream::default();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                on_message(StreamMessage::Cancelled);
                return;
            }
            next = stream.next() => next,
        };
        match next {
            None => break,
            Some(Err(error)) => {
                if cancel.is_cancelled() {
                    on_message(StreamMessage::Cancelled);
                } else {
                    on_message(StreamMessage::Failed(stream_read_error(error)));
                }
                return;
            }
            Some(Ok(chunk)) => {
                for event in sse.feed(&chunk) {
                    if let SseStep::Finished = handle_sse_event(&event, &mut on_message) {
                        return;
                    }
                }
            }
        }
    }
    for event in sse.finish() {
        if let SseStep::Finished = handle_sse_event(&event, &mut on_message) {
            return;
        }
    }
    if cancel.is_cancelled() {
        on_message(StreamMessage::Cancelled);
    } else {
        on_message(StreamMessage::Failed(ApiError::interrupted()));
    }
}

/// Generates a session title by streaming a lightweight Messages request and
/// concatenating its returned text blocks.
pub async fn generate_title(
    origin: &str,
    api_key: &str,
    body: Value,
    cancel: &CancelToken,
) -> Result<String, ApiError> {
    let mut text = String::new();
    let mut terminal_error: Option<ApiError> = None;
    let mut cancelled = false;
    stream_message(origin, api_key, body, cancel, |message| match message {
        StreamMessage::Event(MessageStreamEvent::ContentBlockStart {
            block: OutputBlockStart::Text { text: chunk, .. },
            ..
        }) => {
            text.push_str(&chunk);
        }
        StreamMessage::Event(MessageStreamEvent::ContentBlockDelta {
            delta: ContentBlockDelta::TextDelta(chunk),
            ..
        }) => {
            text.push_str(&chunk);
        }
        StreamMessage::Event(_) | StreamMessage::Done => {}
        StreamMessage::Cancelled => {
            cancelled = true;
        }
        StreamMessage::Failed(error) => {
            terminal_error = Some(error);
        }
    })
    .await;
    if cancelled || cancel.is_cancelled() {
        return Err(ApiError::interrupted());
    }
    if let Some(error) = terminal_error {
        return Err(error);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn sse_event(name: &str, data: &str) -> ServerSentEvent {
        ServerSentEvent {
            event: name.to_owned(),
            data: data.to_owned(),
            last_event_id: String::new(),
        }
    }

    #[tokio::test]
    async fn cancel_token_is_idempotent_and_wakes_waiters() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        let waiter = token.clone();
        let task = tokio::spawn(async move {
            waiter.cancelled().await;
        });
        token.cancel();
        token.cancel();
        assert!(token.is_cancelled());
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("waiter wakes")
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), token.cancelled())
            .await
            .expect("already cancelled token returns immediately");
    }

    #[test]
    fn detects_file_blocks_for_beta_header() {
        assert!(has_file(&json!({
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "x"}]},
                {"role": "user", "content": [{"type": "image"}, {"type": "text"}]}
            ]
        })));
        assert!(has_file(&json!({
            "messages": [
                {"content": [{"type": "document"}]}
            ]
        })));
        assert!(!has_file(&json!({
            "messages": [{"content": [{"type": "text", "text": "x"}]}]
        })));
        assert!(!has_file(&json!({"messages": "not an array"})));
        assert!(!has_file(&json!({"messages": [{"content": "text only"}]})));
        assert!(!has_file(&json!({})));
    }

    #[test]
    fn builds_anthropic_and_bearer_headers() {
        let headers = anthropic_headers("sk-test", true);
        assert_eq!(headers.get("x-api-key").unwrap(), "sk-test");
        assert_eq!(headers.get("anthropic-beta").unwrap(), FILES_BETA);
        assert!(headers.get(CONTENT_TYPE).is_none());

        let headers = anthropic_headers("sk-test", false);
        assert_eq!(headers.get("x-api-key").unwrap(), "sk-test");
        assert!(headers.get("anthropic-beta").is_none());

        let headers = anthropic_headers("bad\nkey", true);
        assert!(headers.get("x-api-key").is_none());
        assert_eq!(headers.get("anthropic-beta").unwrap(), FILES_BETA);

        let headers = bearer_headers("sk-test");
        assert_eq!(
            headers.get(AUTHORIZATION).unwrap(),
            &HeaderValue::from_static("Bearer sk-test")
        );
        assert!(bearer_headers("bad\nkey").get(AUTHORIZATION).is_none());
    }

    #[test]
    fn ignores_unparseable_and_unknown_sse_events() {
        let mut messages = Vec::new();
        assert!(matches!(
            handle_sse_event(&sse_event("message", "not json"), &mut |m| messages.push(m)),
            SseStep::Continue
        ));
        assert!(matches!(
            handle_sse_event(
                &sse_event("message", r#"{"type":"ping"}"#),
                &mut |m| messages.push(m)
            ),
            SseStep::Continue
        ));
        assert!(messages.is_empty());
    }

    #[test]
    fn reports_sse_error_payloads_and_event_names() {
        let mut messages = Vec::new();
        let step = handle_sse_event(
            &sse_event(
                "message",
                r#"{"type":"error","error":{"message":"overloaded"}}"#,
            ),
            &mut |message| messages.push(message),
        );
        assert!(matches!(step, SseStep::Finished));
        assert_eq!(messages.len(), 1);
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Stream);
                assert_eq!(error.message, "overloaded");
            }
            other => panic!("unexpected message: {other:?}"),
        }

        let mut messages = Vec::new();
        let step = handle_sse_event(
            &sse_event("error", r#"{"message":"upstream failed"}"#),
            &mut |message| messages.push(message),
        );
        assert!(matches!(step, SseStep::Finished));
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Stream);
                assert_eq!(error.message, "upstream failed");
            }
            other => panic!("unexpected message: {other:?}"),
        }

        let mut messages = Vec::new();
        let step = handle_sse_event(
            &sse_event("error", "plain failure"),
            &mut |message| messages.push(message),
        );
        assert!(matches!(step, SseStep::Finished));
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Stream);
                assert_eq!(error.message, "plain failure");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn emits_message_stop_and_done_together() {
        let mut messages = Vec::new();
        let step = handle_sse_event(
            &sse_event("message_stop", r#"{"type":"message_stop"}"#),
            &mut |message| messages.push(message),
        );
        assert!(matches!(step, SseStep::Finished));
        assert_eq!(messages.len(), 2);
        assert!(matches!(
            messages[0],
            StreamMessage::Event(MessageStreamEvent::MessageStop)
        ));
        assert!(matches!(messages[1], StreamMessage::Done));
    }

    #[test]
    fn forwards_decoded_message_events() {
        let mut messages = Vec::new();
        let step = handle_sse_event(
            &sse_event(
                "message",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
            ),
            &mut |message| messages.push(message),
        );
        assert!(matches!(step, SseStep::Continue));
        assert_eq!(messages.len(), 1);
        match &messages[0] {
            StreamMessage::Event(MessageStreamEvent::ContentBlockDelta { index, delta }) => {
                assert_eq!(*index, 0);
                assert_eq!(
                    *delta,
                    crate::domain::types::ContentBlockDelta::TextDelta("hi".to_owned())
                );
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn creates_http_client() {
        assert!(http_client().is_ok());
    }

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver};

    fn header_end(bytes: &[u8]) -> Option<usize> {
        bytes
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|index| index + 4)
    }

    fn http_response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut response = format!("HTTP/1.1 {status}\r\n");
        for (name, value) in headers {
            response.push_str(&format!("{name}: {value}\r\n"));
        }
        response.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        let mut response = response.into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn serve_parts(parts: Vec<(Duration, Vec<u8>)>) -> (String, Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut expected_len = 0;
            let mut end = None;
            loop {
                let read = match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => read,
                };
                request.extend_from_slice(&chunk[..read]);
                if end.is_none()
                    && let Some(found) = header_end(&request)
                {
                    end = Some(found);
                    let headers = String::from_utf8_lossy(&request[..found]).to_ascii_lowercase();
                    expected_len = headers
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                }
                if let Some(found) = end
                    && request.len() >= found + expected_len
                {
                    break;
                }
            }
            let _ = sender.send(request);
            for (delay, bytes) in parts {
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                if stream.write_all(&bytes).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
        });
        (format!("http://{address}"), receiver)
    }

    fn serve_once(response: Vec<u8>) -> (String, Receiver<Vec<u8>>) {
        serve_parts(vec![(Duration::ZERO, response)])
    }

    fn request_body(request: &[u8]) -> &[u8] {
        &request[header_end(request).expect("request headers")..]
    }

    fn request_head(request: &[u8]) -> String {
        String::from_utf8_lossy(&request[..header_end(request).unwrap()]).into_owned()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[tokio::test]
    async fn verifies_api_key_through_models_endpoint() {
        let (origin, received) = serve_once(http_response("200 OK", &[], b""));
        verify_api_key(&origin, "sk-test").await.unwrap();
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = request_head(&request).to_ascii_lowercase();
        assert!(head.starts_with("get /models http/1.1\r\n"));
        assert!(head.contains("authorization: bearer sk-test"));

        let (origin, received) = serve_once(http_response(
            "401 Unauthorized",
            &[("Content-Type", "application/json")],
            br#"{"error":{"message":"invalid key"}}"#,
        ));
        let error = verify_api_key(&origin, "sk-test").await.unwrap_err();
        assert_eq!(error.kind, ApiErrorKind::Http);
        assert_eq!(error.status, Some(401));
        assert_eq!(error.message, "invalid key");
        assert!(received.recv_timeout(Duration::from_secs(5)).is_ok());

        let (origin, _) = serve_once(http_response(
            "500 Internal Server Error",
            &[("Content-Type", "text/plain")],
            b"upstream down",
        ));
        let error = verify_api_key(&origin, "sk-test").await.unwrap_err();
        assert_eq!(error.status, Some(500));
        assert_eq!(error.message, "upstream down");

        let (origin, _) = serve_once(http_response("502 Bad Gateway", &[], b""));
        let error = verify_api_key(&origin, "sk-test").await.unwrap_err();
        assert_eq!(error.status, Some(502));
        assert_eq!(error.message, "Bad Gateway");

        let (origin, received) = serve_once(http_response("200 OK", &[], b""));
        verify_api_key(&origin, "bad\nkey").await.unwrap();
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request_head(&request).to_ascii_lowercase().contains("authorization:"));
    }

    #[tokio::test]
    async fn uploads_file_with_multipart_fields() {
        let (origin, received) = serve_once(http_response(
            "200 OK",
            &[("Content-Type", "application/json")],
            br#"{"id":"file-1","size_bytes":4,"created_at":"t","filename":"a.txt","mime_type":"text/plain"}"#,
        ));
        let uploaded = upload_file(
            &origin,
            "sk-test",
            "a.txt",
            "text/plain",
            b"data".to_vec(),
            Some("user_data"),
        )
        .await
        .unwrap();
        assert_eq!(
            uploaded,
            FileObject {
                id: "file-1".into(),
                size_bytes: 4,
                created_at: "t".into(),
                filename: "a.txt".into(),
                mime_type: "text/plain".into(),
            }
        );
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = request_head(&request);
        let lower = head.to_ascii_lowercase();
        assert!(head.starts_with("POST /anthropic/v1/files HTTP/1.1\r\n"));
        assert!(lower.contains("x-api-key: sk-test"));
        assert!(lower.contains(&format!("anthropic-beta: {FILES_BETA}").to_ascii_lowercase()));
        assert!(lower.contains("content-type: multipart/form-data"));
        let body = request_body(&request);
        assert!(contains(body, b"name=\"file\""));
        assert!(contains(body, b"name=\"purpose\""));
        assert!(contains(body, b"user_data"));
        assert!(contains(body, b"filename=\"a.txt\""));
        assert!(contains(body, b"data"));

        let (origin, received) = serve_once(http_response(
            "200 OK",
            &[("Content-Type", "application/json")],
            br#"{"id":"file-2"}"#,
        ));
        let uploaded = upload_file(&origin, "sk-test", "b.bin", "", vec![1, 2], None)
            .await
            .unwrap();
        assert_eq!(uploaded.id, "file-2");
        assert_eq!(uploaded.size_bytes, 0);
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let body = request_body(&request);
        assert!(!contains(body, b"name=\"purpose\""));
        assert!(contains(body, b"filename=\"b.bin\""));

        let error = upload_file(
            "http://127.0.0.1:1",
            "sk-test",
            "a.txt",
            "bad mime",
            vec![],
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind, ApiErrorKind::Protocol);

        let (origin, _) = serve_once(http_response(
            "200 OK",
            &[("Content-Type", "application/json")],
            b"not json",
        ));
        let error = upload_file(&origin, "sk-test", "a.txt", "", vec![], None)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ApiErrorKind::Protocol);
    }

    fn sse_response(events: &[&str]) -> Vec<u8> {
        let body = events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect::<String>();
        http_response(
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            body.as_bytes(),
        )
    }

    #[tokio::test]
    async fn streams_sse_events_and_marks_done() {
        let (origin, received) = serve_once(sse_response(&[
            r#"{"type":"message_start","message":{"id":"m1","model":"deepseek-flash"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
            r#"{"type":"message_stop"}"#,
        ]));
        let cancel = CancelToken::new();
        let mut messages = Vec::new();
        let body = json!({
            "model": "deepseek-flash",
            "messages": [{"role": "user", "content": "hello"}]
        });
        stream_message(&origin, "sk-key", body, &cancel, |message| {
            messages.push(message);
        })
        .await;
        assert_eq!(messages.len(), 4);
        assert!(matches!(
            messages[0],
            StreamMessage::Event(MessageStreamEvent::MessageStart { .. })
        ));
        assert!(matches!(
            messages[1],
            StreamMessage::Event(MessageStreamEvent::ContentBlockDelta { index: 0, .. })
        ));
        assert!(matches!(
            messages[2],
            StreamMessage::Event(MessageStreamEvent::MessageStop)
        ));
        assert!(matches!(messages[3], StreamMessage::Done));

        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = request_head(&request).to_ascii_lowercase();
        assert!(head.starts_with("post /anthropic/v1/messages http/1.1\r\n"));
        assert!(head.contains("x-api-key: sk-key"));
        assert!(head.contains("content-type: application/json"));
        assert!(head.contains("accept: text/event-stream"));
        assert!(!head.contains("anthropic-beta"));
        let body: Value = serde_json::from_slice(request_body(&request)).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["content"], "hello");
    }

    #[tokio::test]
    async fn stream_sets_beta_header_for_file_blocks() {
        let (origin, received) = serve_once(sse_response(&[r#"{"type":"message_stop"}"#]));
        let body = json!({
            "messages": [{
                "role": "user",
                "content": [{"type": "image", "source": {"type": "file", "file_id": "f1"}}]
            }]
        });
        let mut messages = Vec::new();
        stream_message(
            &origin,
            "sk-key",
            body,
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        assert!(matches!(messages.last(), Some(StreamMessage::Done)));
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = request_head(&request).to_ascii_lowercase();
        assert!(head.contains(&format!("anthropic-beta: {FILES_BETA}").to_ascii_lowercase()));
    }

    #[tokio::test]
    async fn stream_reports_http_protocol_and_error_events() {
        let (origin, _) = serve_once(http_response(
            "429 Too Many Requests",
            &[("Content-Type", "application/json")],
            br#"{"error":{"message":"slow down"}}"#,
        ));
        let mut messages = Vec::new();
        stream_message(
            &origin,
            "sk-key",
            json!({}),
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        assert_eq!(messages.len(), 1);
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Http);
                assert_eq!(error.status, Some(429));
                assert_eq!(error.message, "slow down");
            }
            other => panic!("unexpected message: {other:?}"),
        }

        let (origin, _) = serve_once(http_response(
            "200 OK",
            &[("Content-Type", "application/json")],
            b"not event stream",
        ));
        let mut messages = Vec::new();
        stream_message(
            &origin,
            "sk-key",
            json!({}),
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Protocol);
                assert_eq!(error.status, Some(200));
                assert_eq!(error.message, "not event stream");
            }
            other => panic!("unexpected message: {other:?}"),
        }

        let (origin, _) = serve_once(sse_response(&[
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"partial"}}"#,
            r#"{"type":"error","error":{"message":"stream broke"}}"#,
        ]));
        let mut messages = Vec::new();
        stream_message(
            &origin,
            "sk-key",
            json!({}),
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        assert_eq!(messages.len(), 2);
        assert!(matches!(messages[0], StreamMessage::Event(_)));
        match &messages[1] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Stream);
                assert_eq!(error.message, "stream broke");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[tokio::test]
    async fn stream_reports_interruption_and_network_errors() {
        let (origin, _) = serve_once(sse_response(&[
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"partial"}}"#,
        ]));
        let mut messages = Vec::new();
        stream_message(
            &origin,
            "sk-key",
            json!({}),
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        assert_eq!(messages.len(), 2);
        assert!(matches!(messages[0], StreamMessage::Event(_)));
        match &messages[1] {
            StreamMessage::Failed(error) => assert_eq!(error.kind, ApiErrorKind::Interrupted),
            other => panic!("unexpected message: {other:?}"),
        }

        let mut messages = Vec::new();
        stream_message(
            "http://127.0.0.1:1",
            "sk-key",
            json!({}),
            &CancelToken::new(),
            |message| messages.push(message),
        )
        .await;
        assert_eq!(messages.len(), 1);
        match &messages[0] {
            StreamMessage::Failed(error) => {
                assert_eq!(error.kind, ApiErrorKind::Network);
                assert_eq!(error.message, "could not connect to the API origin");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[tokio::test]
    async fn stream_cancels_before_and_during_streaming() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let mut messages = Vec::new();
        stream_message(
            "http://127.0.0.1:1",
            "sk-key",
            json!({}),
            &cancel,
            |message| messages.push(message),
        )
        .await;
        assert_eq!(messages.len(), 1);
        assert!(matches!(messages[0], StreamMessage::Cancelled));

        let first = b"data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n\n";
        let second = b"data: {\"type\":\"message_stop\"}\n\n";
        let body_len = first.len() + second.len();
        let mut header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
        )
        .into_bytes();
        header.extend_from_slice(first);
        let (origin, _received) = serve_parts(vec![
            (Duration::ZERO, header),
            (Duration::from_millis(250), second.to_vec()),
        ]);
        let cancel = CancelToken::new();
        let cancel_in_callback = cancel.clone();
        let mut messages = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(3),
            stream_message(&origin, "sk-key", json!({}), &cancel, |message| {
                if matches!(message, StreamMessage::Event(_)) {
                    cancel_in_callback.cancel();
                }
                messages.push(message);
            }),
        )
        .await
        .expect("cancellation returns promptly");
        assert!(matches!(
            messages.last(),
            Some(StreamMessage::Cancelled)
        ));
        assert!(
            !messages
                .iter()
                .any(|message| matches!(message, StreamMessage::Done))
        );
    }

    #[tokio::test]
    async fn cancel_token_wakes_multiple_concurrent_waiters() {
        let token = CancelToken::new();
        let t1 = token.clone();
        let t2 = token.clone();
        let w1 = tokio::spawn(async move { t1.cancelled().await });
        let w2 = tokio::spawn(async move { t2.cancelled().await });
        tokio::task::yield_now().await;
        token.cancel();
        tokio::time::timeout(Duration::from_secs(1), async {
            w1.await.unwrap();
            w2.await.unwrap();
        })
        .await
        .expect("both waiters wake on cancel");
    }

    #[tokio::test]
    async fn generates_title_from_streamed_text_blocks() {
        let (origin, received) = serve_once(sse_response(&[
            r#"{"type":"message_start","message":{"id":"m1","model":"deepseek-flash"}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":"Rust "}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Sorting Guide"}}"#,
            r#"{"type":"message_stop"}"#,
        ]));
        let cancel = CancelToken::new();
        let title = generate_title(
            &origin,
            "sk-title",
            json!({ "model": "deepseek-flash", "messages": [] }),
            &cancel,
        )
        .await
        .expect("generated title");
        assert_eq!(title, "Rust Sorting Guide");
        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request_head(&request).starts_with("POST /anthropic/v1/messages HTTP/1.1\r\n"));
    }

    #[tokio::test]
    async fn generate_title_propagates_http_error_and_cancellation() {
        let (origin, _) = serve_once(http_response(
            "500 Internal Server Error",
            &[("Content-Type", "application/json")],
            br#"{"error":{"message":"boom"}}"#,
        ));
        let err = generate_title(&origin, "sk-title", json!({}), &CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::Http);
        assert_eq!(err.status, Some(500));

        let cancelled = CancelToken::new();
        cancelled.cancel();
        let err = generate_title(&origin, "sk-title", json!({}), &cancelled)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::Interrupted);
    }
}
