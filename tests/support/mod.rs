#![allow(dead_code)]

pub mod db;
pub mod desktop;
pub mod mobile;

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct MockRequest {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl MockRequest {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("request body is JSON")
    }
}

#[derive(Clone, Debug)]
pub struct SseChunk {
    pub delay_ms: u64,
    pub data: String,
}

pub enum MockReply {
    Json {
        status: u16,
        value: serde_json::Value,
    },
    Text {
        status: u16,
        content_type: String,
        body: String,
    },
    Sse {
        chunks: Vec<SseChunk>,
    },
    SseGated {
        before: Vec<SseChunk>,
        after: Vec<SseChunk>,
        gate: Arc<AtomicBool>,
    },
    Empty {
        status: u16,
    },
}

impl MockReply {
    pub fn json(value: serde_json::Value) -> Self {
        Self::Json { status: 200, value }
    }

    pub fn status_json(status: u16, value: serde_json::Value) -> Self {
        Self::Json { status, value }
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::Json {
            status,
            value: serde_json::json!({ "error": { "message": message } }),
        }
    }

    pub fn sse(events: &[&str]) -> Self {
        Self::Sse {
            chunks: events
                .iter()
                .map(|event| SseChunk {
                    delay_ms: 0,
                    data: (*event).to_owned(),
                })
                .collect(),
        }
    }

    pub fn sse_chunks(chunks: Vec<(u64, String)>) -> Self {
        Self::Sse {
            chunks: chunks
                .into_iter()
                .map(|(delay_ms, data)| SseChunk { delay_ms, data })
                .collect(),
        }
    }
}

pub struct MockServer {
    pub origin: String,
    requests: Arc<Mutex<Vec<MockRequest>>>,
    shutdown: Arc<AtomicBool>,
}

impl MockServer {
    pub fn start(
        handler: impl Fn(&MockRequest, usize) -> MockReply + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().expect("server address");
        listener.set_nonblocking(true).expect("nonblocking listener");
        let origin = format!("http://127.0.0.1:{}", address.port());
        let requests = Arc::new(Mutex::new(Vec::<MockRequest>::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let handler = Arc::new(handler);
        let counter = Arc::new(AtomicUsize::new(0));
        let requests_for_thread = requests.clone();
        let shutdown_for_thread = shutdown.clone();
        thread::spawn(move || {
            while !shutdown_for_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let requests = requests_for_thread.clone();
                        let handler = handler.clone();
                        let counter = counter.clone();
                        thread::spawn(move || {
                            handle_connection(stream, requests, handler, counter);
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });
        Self {
            origin,
            requests,
            shutdown,
        }
    }

    pub fn requests(&self) -> Vec<MockRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

type MockHandler = Arc<dyn Fn(&MockRequest, usize) -> MockReply + Send + Sync>;

fn handle_connection(
    mut stream: TcpStream,
    requests: Arc<Mutex<Vec<MockRequest>>>,
    handler: MockHandler,
    counter: Arc<AtomicUsize>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let index = counter.fetch_add(1, Ordering::SeqCst);
    requests.lock().unwrap().push(request.clone());
    let reply = handler(&request, index);
    let _ = write_reply(&mut stream, reply);
}

fn read_request(stream: &mut TcpStream) -> Option<MockRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break position;
        }
        if buffer.len() > 1024 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    if headers
        .get("expect")
        .is_some_and(|value| value.eq_ignore_ascii_case("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = stream.flush();
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = buffer[header_end + 4..].to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    Some(MockRequest {
        method,
        path,
        headers,
        body,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn write_reply(stream: &mut TcpStream, reply: MockReply) -> std::io::Result<()> {
    match reply {
        MockReply::Json { status, value } => {
            let body = serde_json::to_vec(&value).unwrap_or_default();
            write!(
                stream,
                "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status,
                reason(status),
                body.len()
            )?;
            stream.write_all(&body)?;
        }
        MockReply::Text {
            status,
            content_type,
            body,
        } => {
            write!(
                stream,
                "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status,
                reason(status),
                content_type,
                body.len()
            )?;
            stream.write_all(body.as_bytes())?;
        }
        MockReply::Sse { chunks } => {
            write_sse_header(stream)?;
            write_sse_chunks(stream, chunks)?;
            stream.write_all(b"0\r\n\r\n")?;
        }
        MockReply::SseGated {
            before,
            after,
            gate,
        } => {
            write_sse_header(stream)?;
            write_sse_chunks(stream, before)?;
            while !gate.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            write_sse_chunks(stream, after)?;
            stream.write_all(b"0\r\n\r\n")?;
        }
        MockReply::Empty { status } => {
            write!(
                stream,
                "HTTP/1.1 {} {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                status,
                reason(status)
            )?;
        }
    }
    stream.flush()
}

fn write_sse_header(stream: &mut TcpStream) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    )?;
    stream.flush()
}

fn write_sse_chunks(stream: &mut TcpStream, chunks: Vec<SseChunk>) -> std::io::Result<()> {
    for chunk in chunks {
        if chunk.delay_ms > 0 {
            thread::sleep(Duration::from_millis(chunk.delay_ms));
        }
        let bytes = chunk.data.as_bytes();
        if bytes.is_empty() {
            continue;
        }
        write!(stream, "{:x}\r\n", bytes.len())?;
        stream.write_all(bytes)?;
        stream.write_all(b"\r\n")?;
        stream.flush()?;
    }
    Ok(())
}

pub fn sse_event(event: &str, data: serde_json::Value) -> String {
    format!("event: {event}\ndata: {data}\n\n")
}

pub fn text_stream_events(parts: &[&str], title: Option<&str>) -> Vec<String> {
    let mut events = vec![
        sse_event(
            "message_start",
            serde_json::json!({
                "type": "message_start",
                "message": {
                    "id": "mock-message",
                    "model": "deepseek-flash",
                    "usage": {
                        "input_tokens": 10,
                        "cache_creation_input_tokens": 0,
                        "cache_read_input_tokens": 0,
                        "output_tokens": 0
                    }
                }
            }),
        ),
        sse_event(
            "content_block_start",
            serde_json::json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": { "type": "text", "text": "" }
            }),
        ),
    ];
    for part in parts {
        events.push(sse_event(
            "content_block_delta",
            serde_json::json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": { "type": "text_delta", "text": part }
            }),
        ));
    }
    events.push(sse_event(
        "content_block_stop",
        serde_json::json!({ "type": "content_block_stop", "index": 0 }),
    ));
    let mut delta = serde_json::json!({
        "type": "message_delta",
        "delta": { "stop_reason": "end_turn", "stop_sequence": null },
        "usage": {
            "input_tokens": 10,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 0,
            "output_tokens": 5
        }
    });
    if let Some(title) = title {
        delta["delta"]["title"] = serde_json::Value::String(title.to_owned());
    }
    events.push(sse_event("message_delta", delta));
    events.push(sse_event("message_stop", serde_json::json!({ "type": "message_stop" })));
    events
}
