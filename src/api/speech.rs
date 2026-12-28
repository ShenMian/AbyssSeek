use futures_util::StreamExt;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

use super::client::{
    CancelToken, bearer_headers, http_client, network_error, read_error_response,
    stream_read_error,
};
use super::error::ApiError;
use crate::domain::settings::TtsVoice;
use crate::domain::types::ApiErrorKind;

/// Uploads WAV audio to `POST /v1/tools/asr` and returns the transcript.
pub async fn transcribe_with_cancel(
    origin: &str,
    api_key: &str,
    wav: Vec<u8>,
    cancel: &CancelToken,
) -> Result<String, ApiError> {
    let form = Form::new().part(
        "file",
        Part::bytes(wav)
            .file_name("recording.wav")
            .mime_str("audio/wav")
            .map_err(|error| ApiError::protocol(error.to_string()))?,
    );
    let request = http_client()?
        .post(format!("{origin}/v1/tools/asr"))
        .headers(bearer_headers(api_key))
        .multipart(form)
        .send();
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(ApiError::interrupted()),
        result = request => result.map_err(network_error)?,
    };
    if !response.status().is_success() {
        return Err(read_error_response(response, ApiErrorKind::Http).await);
    }
    let reading = response.text();
    let raw = tokio::select! {
        _ = cancel.cancelled() => return Err(ApiError::interrupted()),
        result = reading => result.map_err(|error| ApiError::protocol(error.to_string()))?,
    };
    let body: Value = serde_json::from_str(&raw).map_err(|_| ApiError::protocol(raw.clone()))?;
    body.get("text")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ApiError::protocol(raw))
}

/// Streams raw 24kHz mono 16-bit little-endian PCM from `POST /v1/tools/tts`.
pub async fn synthesize_stream(
    origin: &str,
    api_key: &str,
    text: &str,
    voice: TtsVoice,
    cancel: &CancelToken,
    mut on_chunk: impl FnMut(&[u8]),
) -> Result<(), ApiError> {
    let mut headers = bearer_headers(api_key);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let body = json!({
        "text": text,
        "voice_id": voice.as_str(),
        "format": "pcm",
        "filter_markdown": true,
    });
    let response = tokio::select! {
        _ = cancel.cancelled() => return Ok(()),
        result = http_client()?.post(format!("{origin}/v1/tools/tts")).headers(headers).json(&body).send() => {
            result.map_err(network_error)?
        }
    };
    if !response.status().is_success() {
        return Err(read_error_response(response, ApiErrorKind::Http).await);
    }
    let mut stream = response.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Ok(()),
            next = stream.next() => next,
        };
        match next {
            None => return Ok(()),
            Some(Err(error)) => {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                return Err(stream_read_error(error));
            }
            Some(Ok(chunk)) => on_chunk(&chunk),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    fn http_response(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn header_end(bytes: &[u8]) -> Option<usize> {
        bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|index| index + 4)
    }

    fn serve_once(response: Vec<u8>) -> (String, Receiver<Vec<u8>>) {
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
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        });
        (format!("http://{address}"), receiver)
    }

    fn stalling_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((_stream, _)) = listener.accept() {
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        format!("http://{address}")
    }

    fn request_body(request: &[u8]) -> &[u8] {
        &request[header_end(request).expect("request headers")..]
    }

    #[tokio::test]
    async fn transcribes_wav_with_bearer_auth() {
        let response = http_response("200 OK", "application/json", br#"{"text":"hello"}"#);
        let (origin, received) = serve_once(response);
        let wav = vec![1, 2, 3, 4];
        let transcript = transcribe_with_cancel(&origin, "sk-test", wav, &CancelToken::new())
            .await
            .expect("transcription succeeds");
        assert_eq!(transcript, "hello");

        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = String::from_utf8_lossy(&request[..header_end(&request).unwrap()]);
        assert!(head.starts_with("POST /v1/tools/asr HTTP/1.1\r\n"));
        assert!(head.to_ascii_lowercase().contains("authorization: bearer sk-test"));
        assert!(head.to_ascii_lowercase().contains("content-type: multipart/form-data"));
        let body = request_body(&request);
        assert!(body.windows(b"filename=\"recording.wav\"".len()).any(|w| w == b"filename=\"recording.wav\""));
        assert!(body.windows(b"recording.wav".len()).any(|w| w == b"recording.wav"));
        assert!(body.windows(4).any(|w| w == [1, 2, 3, 4]));
    }

    #[tokio::test]
    async fn transcription_surfaces_server_error_messages() {
        let response = http_response(
            "401 Unauthorized",
            "application/json",
            br#"{"error":{"message":"bad key"}}"#,
        );
        let (origin, _received) = serve_once(response);
        let error = transcribe_with_cancel(&origin, "sk-test", vec![0], &CancelToken::new())
            .await
            .expect_err("401 fails");
        assert_eq!(error.kind, ApiErrorKind::Http);
        assert_eq!(error.status, Some(401));
        assert_eq!(error.message, "bad key");
    }

    #[tokio::test]
    async fn transcription_rejects_malformed_success_bodies() {
        let response = http_response("200 OK", "application/json", br#"not json"#);
        let (origin, _received) = serve_once(response);
        let error = transcribe_with_cancel(&origin, "sk-test", vec![0], &CancelToken::new())
            .await
            .expect_err("malformed body fails");
        assert_eq!(error.kind, ApiErrorKind::Protocol);
        assert_eq!(error.message, "not json");

        let response = http_response("200 OK", "application/json", br#"{"text": 5}"#);
        let (origin, _received) = serve_once(response);
        let error = transcribe_with_cancel(&origin, "sk-test", vec![0], &CancelToken::new())
            .await
            .expect_err("missing text fails");
        assert_eq!(error.kind, ApiErrorKind::Protocol);
    }

    #[tokio::test]
    async fn synthesis_streams_tts_pcm_chunks() {
        let pcm = [0u8, 1, 2, 3, 4, 5, 6, 7];
        let response = http_response("200 OK", "application/octet-stream", &pcm);
        let (origin, received) = serve_once(response);
        let mut collected = Vec::new();
        synthesize_stream(
            &origin,
            "sk-test",
            "hello **world**",
            TtsVoice::Tide,
            &CancelToken::new(),
            |chunk| collected.extend_from_slice(chunk),
        )
        .await
        .expect("synthesis succeeds");
        assert_eq!(collected, pcm);

        let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let head = String::from_utf8_lossy(&request[..header_end(&request).unwrap()]);
        assert!(head.starts_with("POST /v1/tools/tts HTTP/1.1\r\n"));
        let lower = head.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer sk-test"));
        assert!(lower.contains("content-type: application/json"));
        let body: Value = serde_json::from_slice(request_body(&request)).unwrap();
        assert_eq!(
            body,
            json!({
                "text": "hello **world**",
                "voice_id": "tide",
                "format": "pcm",
                "filter_markdown": true,
            })
        );
    }

    #[tokio::test]
    async fn synthesis_surfaces_server_error_messages() {
        let response = http_response(
            "500 Internal Server Error",
            "application/json",
            br#"{"error":{"message":"tts down"}}"#,
        );
        let (origin, _received) = serve_once(response);
        let error = synthesize_stream(
            &origin,
            "sk-test",
            "hello",
            TtsVoice::Stella,
            &CancelToken::new(),
            |_| {},
        )
        .await
        .expect_err("500 fails");
        assert_eq!(error.kind, ApiErrorKind::Http);
        assert_eq!(error.status, Some(500));
        assert_eq!(error.message, "tts down");
    }

    #[tokio::test]
    async fn cancelled_speech_requests_stop_early() {
        let origin = stalling_server();
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = transcribe_with_cancel(&origin, "sk-test", vec![0], &cancel)
            .await
            .expect_err("cancelled transcription fails");
        assert_eq!(error.kind, ApiErrorKind::Interrupted);

        let mut chunks = 0;
        synthesize_stream(&origin, "sk-test", "hello", TtsVoice::Stella, &cancel, |_| {
            chunks += 1;
        })
        .await
        .expect("cancelled synthesis ends cleanly");
        assert_eq!(chunks, 0);
    }
}
