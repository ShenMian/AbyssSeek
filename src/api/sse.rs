/// One dispatched Server-Sent Event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSentEvent {
    pub event: String,
    pub data: String,
    pub last_event_id: String,
}

/// Incremental SSE decoder following the WHATWG event-stream interpretation rules.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: String,
    data: String,
    has_data: bool,
    event_type: String,
    last_event_id: String,
}

impl SseDecoder {
    pub fn push(&mut self, text: &str, out: &mut Vec<ServerSentEvent>) {
        self.buffer.push_str(text);
        let mut pos = 0;
        while let Some((rel_end, sep_len)) = find_line_break(&self.buffer[pos..]) {
            let line_end = pos + rel_end;
            // A trailing CR may be the first half of CRLF.
            if sep_len == 1
                && self.buffer.as_bytes()[line_end] == b'\r'
                && line_end + 1 == self.buffer.len()
            {
                break;
            }
            if let Some(event) = process_line_parts(
                &self.buffer[pos..line_end],
                &mut self.data,
                &mut self.has_data,
                &mut self.event_type,
                &mut self.last_event_id,
            ) {
                out.push(event);
            }
            pos = line_end + sep_len;
        }
        if pos > 0 {
            if pos == self.buffer.len() {
                self.buffer.clear();
            } else {
                self.buffer.drain(..pos);
            }
        }
    }

    pub fn finish(&mut self, out: &mut Vec<ServerSentEvent>) {
        if self.buffer.ends_with('\r') {
            let end = self.buffer.len() - 1;
            if let Some(event) = process_line_parts(
                &self.buffer[..end],
                &mut self.data,
                &mut self.has_data,
                &mut self.event_type,
                &mut self.last_event_id,
            ) {
                out.push(event);
            }
        }
        self.buffer.clear();
        self.data.clear();
        self.has_data = false;
        self.event_type.clear();
    }
}

fn process_line_parts(
    line: &str,
    data: &mut String,
    has_data: &mut bool,
    event_type: &mut String,
    last_event_id: &mut String,
) -> Option<ServerSentEvent> {
    if line.is_empty() {
        let event = (*has_data).then(|| ServerSentEvent {
            event: if event_type.is_empty() {
                "message".to_owned()
            } else {
                std::mem::take(event_type)
            },
            data: std::mem::take(data),
            last_event_id: last_event_id.clone(),
        });
        data.clear();
        *has_data = false;
        event_type.clear();
        return event;
    }
    if line.starts_with(':') {
        return None;
    }
    let (field, value) = match line.find(':') {
        Some(index) => {
            let value = &line[index + 1..];
            (&line[..index], value.strip_prefix(' ').unwrap_or(value))
        }
        None => (line, ""),
    };
    match field {
        "data" => {
            if *has_data {
                data.push('\n');
            }
            data.push_str(value);
            *has_data = true;
        }
        "event" => {
            event_type.clear();
            event_type.push_str(value);
        }
        "id" if !value.contains('\0') => {
            last_event_id.clear();
            last_event_id.push_str(value);
        }
        _ => {}
    }
    None
}

fn find_line_break(buffer: &str) -> Option<(usize, usize)> {
    let bytes = buffer.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => return Some((i, 1)),
            b'\r' => {
                if bytes.get(i + 1) == Some(&b'\n') {
                    return Some((i, 2));
                }
                return Some((i, 1));
            }
            _ => i += 1,
        }
    }
    None
}

/// Decodes one SSE stream incrementally, preserving multi-byte characters across chunks.
#[derive(Debug, Default)]
pub struct SseStream {
    utf8: Vec<u8>,
    decoder: SseDecoder,
}

impl SseStream {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<ServerSentEvent> {
        let mut out = Vec::new();
        if self.utf8.is_empty()
            && let Ok(text) = std::str::from_utf8(chunk)
        {
            self.decoder.push(text, &mut out);
            return out;
        }
        self.utf8.extend_from_slice(chunk);
        loop {
            match std::str::from_utf8(&self.utf8) {
                Ok(text) => {
                    self.decoder.push(text, &mut out);
                    self.utf8.clear();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid > 0 {
                        let text = std::str::from_utf8(&self.utf8[..valid])
                            .expect("prefix is valid UTF-8")
                            .to_owned();
                        self.decoder.push(&text, &mut out);
                        self.utf8.drain(..valid);
                    }
                    if let Some(len) = error.error_len() {
                        // Invalid UTF-8 sequence: replace it and advance past all its bytes.
                        self.decoder.push("\u{FFFD}", &mut out);
                        self.utf8.drain(..len);
                    } else {
                        break;
                    }
                }
            }
        }
        out
    }

    pub fn finish(&mut self) -> Vec<ServerSentEvent> {
        let mut out = Vec::new();
        if !self.utf8.is_empty() {
            let text = String::from_utf8_lossy(&self.utf8).into_owned();
            self.utf8.clear();
            self.decoder.push(&text, &mut out);
        }
        self.decoder.finish(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_across_chunks() {
        let mut stream = SseStream::default();
        assert!(stream.feed(b"event: message_start\r\ndata: {\"ty").is_empty());
        let events = stream.feed("pe\":\"message_start\"}\r\n\r\n: keep-alive\n\ndata: 你".as_bytes());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, "message_start");
        assert_eq!(events[0].data, "{\"type\":\"message_start\"}");
        let mut events = stream.feed("好\n\n".as_bytes());
        events.extend(stream.finish());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, "message");
        assert_eq!(events[0].data, "你好");
    }

    #[test]
    fn joins_multiline_data_and_persists_last_event_id() {
        let mut decoder = SseDecoder::default();
        let mut out = Vec::new();
        decoder.push(": comment\nevent: custom\nid: 7\ndata: first\ndata:second\n\n", &mut out);
        assert_eq!(
            out,
            vec![ServerSentEvent {
                event: "custom".to_owned(),
                data: "first\nsecond".to_owned(),
                last_event_id: "7".to_owned(),
            }]
        );
        out.clear();
        decoder.push("data: next\n\n", &mut out);
        assert_eq!(
            out,
            vec![ServerSentEvent {
                event: "message".to_owned(),
                data: "next".to_owned(),
                last_event_id: "7".to_owned(),
            }]
        );
        out.clear();
        decoder.push("id: bad\0id\ndata: third\n\n", &mut out);
        assert_eq!(out[0].last_event_id, "7");
        out.clear();
        decoder.push("event: empty\n\n", &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn splits_crlf_and_utf8_boundaries() {
        let mut stream = SseStream::default();
        assert!(stream.feed(b"data: one\r").is_empty());
        let events = stream.feed(b"\n\r\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");

        let bytes = "data: 你\r\n\r\n".as_bytes();
        let split = 7;
        let mut stream = SseStream::default();
        assert!(stream.feed(&bytes[..split]).is_empty());
        let events = stream.feed(&bytes[split..]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "你");

        let mut stream = SseStream::default();
        let events = stream.feed(b"data: bad\xffbyte\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "bad\u{fffd}byte");
    }

    #[test]
    fn lone_cr_lines_and_unterminated_final_data() {
        let mut decoder = SseDecoder::default();
        let mut out = Vec::new();
        decoder.push("data: a\rdata: b\r\r", &mut out);
        decoder.finish(&mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "a\nb");

        let mut stream = SseStream::default();
        assert!(stream.feed(b"data: tail").is_empty());
        assert!(stream.finish().is_empty());
    }
}
