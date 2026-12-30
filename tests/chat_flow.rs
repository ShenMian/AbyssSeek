mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use nsh_core::{
    PasteEvent, PastedFile,
    platform::{Idiom, Os},
};
use nsh_engine::{EngineConfig, Points, Size};
use nsh_testing::{Headless, LayoutNode};
use support::{
    MockReply, MockRequest, MockServer, sse_event, text_stream_events,
    desktop::{FIVE_SECONDS, close_settings, configure, desktop_config, start_desktop as start, wait_text},
};

fn verify_or_404(request: &MockRequest) -> MockReply {
    if request.method == "GET" && request.path == "/models" {
        if request
            .headers
            .get("authorization")
            .is_some_and(|value| value.starts_with("Bearer "))
        {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        return MockReply::error(401, "invalid key");
    }
    MockReply::status_json(404, serde_json::json!({}))
}

fn sse_chunks(events: Vec<String>) -> MockReply {
    MockReply::sse_chunks(events.into_iter().map(|event| (0, event)).collect())
}

#[test]
fn verifies_key_with_models_and_clears_key_when_origin_changes() -> Result<(), String> {
    let server = MockServer::start(|request, _| verify_or_404(request));
    let server2 = MockServer::start(|request, _| verify_or_404(request));
    let mut app = start();
    configure(&server, "sk-test-123", &mut app)?;
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/models");
    assert_eq!(
        requests[0].headers.get("authorization").map(String::as_str),
        Some("Bearer sk-test-123")
    );

    // Normalizing the same origin does not clear the key.
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", &format!("{}/", server.origin))?;
    app.press_key("enter")?;
    assert!(!app.screen().matches("id:api-key-input").unwrap());
    assert_eq!(server.requests().len(), 1);

    // A different origin clears the stored key.
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", &server2.origin)?;
    app.press_key("enter")?;
    app.wait_for("id:api-key-input")?;
    assert_eq!(server2.requests().len(), 0);
    Ok(())
}

#[test]
fn rejects_invalid_origin() -> Result<(), String> {
    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.wait_for("id:api-origin-input")?;
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", "https://example.com/path")?;
    app.press_key("enter")?;
    app.wait_for("Enter a valid HTTP or HTTPS origin without a path")?;
    Ok(())
}

#[test]
fn streams_a_reply_and_regenerates_a_branch() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let events = if index == 0 {
                text_stream_events(&["Hello", " from", " mock"], Some("Mock title"))
            } else {
                text_stream_events(&["Regenerated reply"], None)
            };
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-chat", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Hello there")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Hello from mock", FIVE_SECONDS)?;
    wait_text(&mut app, "Mock title", FIVE_SECONDS)?;

    let requests = server.requests();
    let message_request = requests
        .iter()
        .find(|request| request.method == "POST")
        .expect("message request");
    assert_eq!(message_request.path, "/anthropic/v1/messages");
    assert_eq!(
        message_request.headers.get("x-api-key").map(String::as_str),
        Some("sk-chat")
    );
    assert!(!message_request.headers.contains_key("anthropic-beta"));
    let body = message_request.json();
    assert_eq!(body["stream"], true);
    assert_eq!(body["model"], "deepseek-flash");
    assert_eq!(body["thinking"]["type"], "disabled");
    assert_eq!(body["safety_check"]["level"], "high");
    assert_eq!(body["title"]["enabled"], true);
    let messages = body["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["role"], "latest_reminder");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "Hello there");
    let tools = body["tools"].as_array().expect("tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["type"], "deepseek_read_url");

    app.press("role:button[Regenerate]")?;
    wait_text(&mut app, "Regenerated reply", FIVE_SECONDS)?;
    wait_text(&mut app, "2 / 2", FIVE_SECONDS)?;
    // The first version can be selected back.
    app.press("label:Previous version")?;
    wait_text(&mut app, "Hello from mock", FIVE_SECONDS)?;
    wait_text(&mut app, "1 / 2", FIVE_SECONDS)?;
    Ok(())
}

/// Whether the reply text view holding `needle` starts near the top of
/// the window (its cell anchored at the viewport top) rather than the
/// tail-following position far above it.
fn reply_at_top(nodes: &[LayoutNode], needle: &str) -> bool {
    nodes.iter().any(|node| {
        node.text
            .as_ref()
            .is_some_and(|text| text.text.text.contains(needle))
            && (-120.0..200.0).contains(&node.bounds.origin.y.0)
    })
}

#[test]
fn anchors_viewport_to_new_reply_top_on_send() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let tag = if index == 0 { "ANCHOR" } else { "SECOND" };
            let parts = [format!("{tag}FIRST"),
                "\n\n".to_owned(),
                "filler ".repeat(600),
                format!("\n\n{tag}TAIL")];
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            let events = text_stream_events(&refs, None);
            let delayed = events
                .into_iter()
                .enumerate()
                .map(|(i, event)| (i.saturating_sub(1) as u64 * 60, event))
                .collect();
            return MockReply::sse_chunks(delayed);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-anchor", &mut app)?;
    close_settings(&mut app)?;

    // First send happens on the welcome screen; the session list mounts
    // with the reply already streaming and must still anchor to its top.
    app.type_text("text:Enter a message", "Long reply please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "ANCHORTAIL", FIVE_SECONDS)?;
    app.wait_until("reply anchored at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "ANCHORFIRST")
    })?;

    // A follow-up send in the mounted session anchors to the new reply.
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.type_text("id:composer-input", "Again")?;
    app.press("label:Send")?;
    wait_text(&mut app, "SECONDTAIL", FIVE_SECONDS)?;
    app.wait_until("second reply anchored at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "SECONDFIRST")
    })?;
    Ok(())
}

#[test]
fn message_list_scrollbar_drags() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let parts = ["BARFIRST".to_string(),
                "\n\n".to_owned(),
                "filler ".repeat(600),
                "\n\nBARLAST".to_string()];
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            return sse_chunks(text_stream_events(&refs, None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    // A desktop surface, so hovering the list can show its bar.
    let mut config = desktop_config();
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-bar", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "Long reply please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "BARLAST", FIVE_SECONDS)?;
    app.wait_until("reply anchored at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "BARFIRST")
    })?;

    // Scrolling the list far down takes the tail into view.
    app.scroll("id:message-list", Points(5000.0))?;
    app.wait_until("tail in view", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("BARLAST"))
                && (200.0..820.0).contains(&node.bounds.origin.y.0)
        })
    })?;
    Ok(())
}

#[test]
fn terminal_messages_end_above_the_composer() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&[&"Long reply ".repeat(500)], None));
        }
        verify_or_404(request)
    });
    let mut config = EngineConfig::new(abyssseek::app_root());
    config.viewport = Size::new(Points(960.0), Points(480.0));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Terminal;
    config.environment.cell = Some(Size::new(Points(8.0), Points(16.0)));
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-terminal", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("id:composer-input", "Hello")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Long reply", FIVE_SECONDS)?;
    app.scroll("id:message-list", Points(160.0))?;
    let nodes = app.screen().layout_nodes();
    let bounds = |id| {
        nodes.iter().find(|n| n.test_id.as_deref() == Some(id)).unwrap().bounds
    };
    let list = bounds("message-list");
    let input = bounds("composer-input");
    assert!(list.size.height.0 > 0.0);
    assert!(list.origin.y.0 + list.size.height.0 <= input.origin.y.0);
    Ok(())
}

#[test]
fn footer_leaves_scrollbar_strip_at_right_edge() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&["Hello", " from", " mock"], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-strip", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "Hello there")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Hello from mock", FIVE_SECONDS)?;

    // The 1200-wide viewport leaves a 939-wide main column at x=261. The
    // composer footer floating over the list stops 12pt short of the
    // column's right edge, leaving the list's scrollbar strip uncovered,
    // while the composer keeps its centered 776-wide place (right edge at
    // 261 + 16 + (907 - 776) / 2 + 776 = 1118.5).
    let near = |value: f32, expected: f32| (value - expected).abs() <= 1.0;
    app.wait_until("footer leaves scrollbar strip", FIVE_SECONDS, move |screen| {
        let nodes = screen.layout_nodes();
        let footer_clear = nodes.iter().any(|node| {
            near(node.bounds.origin.x.0, 261.0)
                && near(node.bounds.size.width.0, 927.0)
                && near(
                    node.bounds.origin.y.0 + node.bounds.size.height.0,
                    800.0,
                )
        });
        let composer_right = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("composer-input"))
            .map(|node| node.bounds.origin.x.0 + node.bounds.size.width.0);
        footer_clear && composer_right.is_some_and(|right| near(right, 1118.5))
    })?;
    Ok(())
}

#[test]
fn thinking_preview_auto_scrolls_and_collapses_when_answer_starts() -> Result<(), String> {
    let reasoning = (1..=12)
        .map(|line| format!("REASONLINE{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let reasoning_for_handler = reasoning.clone();
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let answer = if index == 0 {
                "Visible answer"
            } else {
                "Visible answer two"
            };
            let events = vec![
                (
                    0,
                    sse_event(
                        "message_start",
                        serde_json::json!({
                            "type": "message_start",
                            "message": { "id": "m-think", "model": "deepseek-flash" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_start",
                        serde_json::json!({
                            "type": "content_block_start",
                            "index": 0,
                            "content_block": { "type": "thinking", "thinking": "" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": { "type": "thinking_delta", "thinking": reasoning_for_handler }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_stop",
                        serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                    ),
                ),
                (
                    1_500,
                    sse_event(
                        "content_block_start",
                        serde_json::json!({
                            "type": "content_block_start",
                            "index": 1,
                            "content_block": { "type": "text", "text": "" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 1,
                            "delta": { "type": "text_delta", "text": answer }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_stop",
                        serde_json::json!({ "type": "content_block_stop", "index": 1 }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "message_delta",
                        serde_json::json!({
                            "type": "message_delta",
                            "delta": { "stop_reason": "end_turn", "stop_sequence": null }
                        }),
                    ),
                ),
                (0, sse_event("message_stop", serde_json::json!({ "type": "message_stop" }))),
            ];
            return MockReply::sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-think", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.press("label:Think")?;
    app.type_text("text:Enter a message", "Think please")?;
    app.press("label:Send")?;
    app.wait_until("thinking preview scrolls to its latest line", FIVE_SECONDS, |screen| {
        let nodes = screen.layout_nodes();
        let Some(preview) = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("thinking-preview"))
        else {
            return false;
        };
        let Some(reasoning) = nodes
            .iter()
            .find(|node| {
                node.text
                    .as_ref()
                    .is_some_and(|text| text.text.text.contains("REASONLINE12"))
            })
        else {
            return false;
        };
        let preview_height = preview.bounds.size.height.0;
        let preview_bottom = preview.bounds.origin.y.0 + preview_height;
        let scrolled_bottom = reasoning.bounds.origin.y.0 + reasoning.bounds.size.height.0;
        (preview_height - 130.0).abs() <= 1.0
            && preview.scroll.as_ref().is_some_and(|scroll| {
                scroll
                    .content_size
                    .is_some_and(|size| size.height.0 > preview_height + 1.0)
            })
            && (scrolled_bottom - preview_bottom).abs() <= 2.0
    })?;

    wait_text(&mut app, "Visible answer", FIVE_SECONDS)?;
    app.wait_until("thinking collapses when answer starts", FIVE_SECONDS, |screen| {
        !screen
            .texts()
            .iter()
            .any(|text| text.contains("REASONLINE"))
    })?;

    app.press("id:thinking-toggle")?;
    wait_text(&mut app, "REASONLINE12", FIVE_SECONDS)?;
    app.press("id:thinking-toggle")?;
    app.wait_until("thinking collapses again", FIVE_SECONDS, |screen| {
        !screen
            .texts()
            .iter()
            .any(|text| text.contains("REASONLINE"))
    })?;

    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.type_text("id:composer-input", "Again")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Visible answer two", FIVE_SECONDS)?;
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("REASONLINE"))
    );
    Ok(())
}

#[test]
fn thinking_collapse_keeps_the_visible_position() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let release = Arc::new(AtomicBool::new(false));
    let release_for_handler = release.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                let filler = "history filler ".repeat(400);
                let parts = vec!["HISTORYFIRST", "\n\n", filler.as_str(), "\n\nHISTORYTAIL"];
                return MockReply::sse_chunks(
                    text_stream_events(&parts, None)
                        .into_iter()
                        .map(|event| (0, event))
                        .collect(),
                );
            }
            let reasoning = (1..=12)
                .map(|line| format!("REASONLINE{line}"))
                .collect::<Vec<_>>()
                .join("\n");
            let before = vec![
                (
                    0,
                    sse_event(
                        "message_start",
                        serde_json::json!({
                            "type": "message_start",
                            "message": { "id": "m-position", "model": "deepseek-flash" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_start",
                        serde_json::json!({
                            "type": "content_block_start",
                            "index": 0,
                            "content_block": { "type": "thinking", "thinking": "" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": { "type": "thinking_delta", "thinking": reasoning }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_stop",
                        serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                    ),
                ),
            ];
            let after = vec![
                (
                    0,
                    sse_event(
                        "content_block_start",
                        serde_json::json!({
                            "type": "content_block_start",
                            "index": 1,
                            "content_block": { "type": "text", "text": "" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 1,
                            "delta": { "type": "text_delta", "text": "Visible answer" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_stop",
                        serde_json::json!({ "type": "content_block_stop", "index": 1 }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "message_delta",
                        serde_json::json!({
                            "type": "message_delta",
                            "delta": { "stop_reason": "end_turn", "stop_sequence": null }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event("message_stop", serde_json::json!({ "type": "message_stop" })),
                ),
            ];
            return MockReply::SseGated {
                before: before
                    .into_iter()
                    .map(|(delay_ms, data)| support::SseChunk { delay_ms, data })
                    .collect(),
                after: after
                    .into_iter()
                    .map(|(delay_ms, data)| support::SseChunk { delay_ms, data })
                    .collect(),
                gate: release_for_handler.clone(),
            };
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-collapse", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Hello history")?;
    app.press("label:Send")?;
    wait_text(&mut app, "HISTORYTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.press("label:Think")?;
    app.type_text("id:composer-input", "Think please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "REASONLINE12", FIVE_SECONDS)?;
    app.wait(Duration::from_millis(900))?;
    let position = |nodes: &[LayoutNode], needle: &str| {
        nodes
            .iter()
            .find_map(|node| match &node.text {
                Some(text) if text.text.text.contains(needle) => Some(node.bounds.origin.y.0),
                _ => None,
            })
            .or_else(|| {
                nodes
                    .iter()
                    .find(|node| node.test_id.as_deref() == Some(needle))
                    .map(|node| node.bounds.origin.y.0)
            })
            .expect(needle)
    };
    let before = app.screen().layout_nodes();
    let toggle_before = position(&before, "thinking-toggle");
    let history_before = position(&before, "HISTORYTAIL");
    release.store(true, Ordering::SeqCst);

    wait_text(&mut app, "Visible answer", FIVE_SECONDS)?;
    app.wait_until("thinking collapses when answer starts", FIVE_SECONDS, |screen| {
        !screen.texts().iter().any(|text| text.contains("REASONLINE"))
    })?;
    let after = app.screen().layout_nodes();
    let toggle_after = position(&after, "thinking-toggle");
    let history_after = position(&after, "HISTORYTAIL");
    assert!(
        (toggle_after - toggle_before).abs() <= 1.0,
        "fold title moved from {toggle_before} to {toggle_after}"
    );
    assert!(
        (history_after - history_before).abs() <= 1.0,
        "history moved from {history_before} to {history_after}"
    );
    Ok(())
}

#[test]
fn long_reply_stops_scrolling_at_answer_start_not_thinking_title() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                let filler = "history filler ".repeat(400);
                let parts = vec!["HISTORYFIRST", "\n\n", filler.as_str(), "\n\nHISTORYTAIL"];
                return MockReply::sse_chunks(
                    text_stream_events(&parts, None)
                        .into_iter()
                        .map(|event| (0, event))
                        .collect(),
                );
            }
            let mut events = vec![
                (
                    0,
                    sse_event(
                        "message_start",
                        serde_json::json!({
                            "type": "message_start",
                            "message": { "id": "m-long-think", "model": "deepseek-flash" }
                        }),
                    ),
                ),
                (
                    0,
                    sse_event(
                        "content_block_start",
                        serde_json::json!({
                            "type": "content_block_start",
                            "index": 0,
                            "content_block": { "type": "thinking", "thinking": "" }
                        }),
                    ),
                ),
            ];
            for line in 1..=12 {
                events.push((
                    40,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": {
                                "type": "thinking_delta",
                                "thinking": format!("REASONLINE{line}\n")
                            }
                        }),
                    ),
                ));
            }
            events.push((
                0,
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                ),
            ));
            events.push((
                300,
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 1,
                        "content_block": { "type": "text", "text": "" }
                    }),
                ),
            ));
            for line in 0..28 {
                let text = if line == 0 {
                    "ANSWERSTART\n\n".to_owned()
                } else {
                    format!("answer filler line {line}\n\n")
                };
                events.push((
                    90,
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 1,
                            "delta": { "type": "text_delta", "text": text }
                        }),
                    ),
                ));
            }
            events.push((
                0,
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 1 }),
                ),
            ));
            events.push((
                0,
                sse_event(
                    "message_delta",
                    serde_json::json!({
                        "type": "message_delta",
                        "delta": { "stop_reason": "end_turn", "stop_sequence": null }
                    }),
                ),
            ));
            events.push((
                0,
                sse_event("message_stop", serde_json::json!({ "type": "message_stop" })),
            ));
            return MockReply::sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-answer-start", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Hello history")?;
    app.press("label:Send")?;
    wait_text(&mut app, "HISTORYTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.press("label:Think")?;
    app.type_text("id:composer-input", "Think please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "ANSWERSTART", FIVE_SECONDS)?;
    app.wait_until("answer follows the growing reply", FIVE_SECONDS, |screen| {
        let nodes = screen.layout_nodes();
        let list = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("message-list"));
        let first = nodes.iter().find(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("ANSWERSTART"))
        });
        let tail = nodes.iter().find(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("answer filler line 6"))
        });
        match (list, first, tail) {
            (Some(list), Some(first), Some(tail)) => {
                let top = list.bounds.origin.y.0;
                let bottom = top + list.bounds.size.height.0;
                first.bounds.origin.y.0 > top + 40.0
                    && tail.bounds.origin.y.0 >= top
                    && tail.bounds.origin.y.0 < bottom
            }
            _ => false,
        }
    })?;
    wait_text(&mut app, "answer filler line 27", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    // The reply outgrows the viewport, so the view stops with the answer's
    // first line at the list top (about y=60) and the fold title scrolled
    // just above it, rather than stopping at the title.
    app.wait_until("answer anchored at its first line", FIVE_SECONDS, |screen| {
        let nodes = screen.layout_nodes();
        let answer = nodes.iter().find(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("ANSWERSTART"))
        });
        let toggle = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("thinking-toggle"));
        match (answer, toggle) {
            (Some(answer), Some(toggle)) => {
                (55.0..=75.0).contains(&answer.bounds.origin.y.0)
                    && toggle.bounds.origin.y.0 < 30.0
            }
            _ => false,
        }
    })?;
    Ok(())
}

#[test]
fn edits_a_question_into_a_new_branch_that_can_be_switched() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let parts: &[&str] = if index == 0 {
                &["Original answer"]
            } else {
                &["Edited answer"]
            };
            return sse_chunks(text_stream_events(parts, None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-edit", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("id:composer-input", "Original question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Original answer", FIVE_SECONDS)?;
    app.wait_for("label:Edit message")?;

    app.press("label:Edit message")?;
    app.wait_for("id:edit-input")?;
    app.clear("id:edit-input")?;
    app.type_text("id:edit-input", "Edited question")?;
    app.press("id:edit-send")?;
    wait_text(&mut app, "Edited answer", FIVE_SECONDS)?;
    app.wait_for("label:Previous version")?;
    assert!(app.screen().texts().iter().any(|text| text.contains("2 / 2")));
    assert!(app.screen().texts().iter().any(|text| text.contains("Edited question")));

    let posts_snapshot = server
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .collect::<Vec<_>>();
    assert_eq!(posts_snapshot.len(), 2);
    let second = posts_snapshot[1].json();
    let messages = second["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "latest_reminder");
    assert_eq!(messages[1]["content"], "Edited question");
    assert!(!serde_json::to_string(messages).unwrap().contains("Original question"));

    app.press("label:Previous version")?;
    wait_text(&mut app, "Original answer", FIVE_SECONDS)?;
    app.wait_for("Original question")?;
    assert!(!app.screen().texts().iter().any(|text| text.contains("Edited question")));
    assert!(app.screen().texts().iter().any(|text| text.contains("1 / 2")));

    app.press("label:Next version")?;
    wait_text(&mut app, "Edited answer", FIVE_SECONDS)?;
    assert!(app.screen().texts().iter().any(|text| text.contains("Edited question")));
    Ok(())
}

#[test]
fn uploads_a_pasted_image_and_sends_it_as_a_file_block() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/files" {
            return MockReply::json(serde_json::json!({
                "id": "file_mock_1",
                "size_bytes": 16,
                "created_at": "0",
                "filename": "photo.png",
                "mime_type": "image/png"
            }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&["Image answer"], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-upload", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;

    let mut paste = PasteEvent::default();
    paste.files = vec![PastedFile::new(
        "photo.png",
        "image/png",
        b"\x89PNG\r\n\x1a\nfake-image-bytes".to_vec(),
    )];
    app.paste("id:composer-input", &paste)?;
    app.wait_until(
        "upload ready",
        FIVE_SECONDS,
        |screen| screen.enabled("label:Send").unwrap_or(false),
    )?;
    app.press("label:Send")?;
    wait_text(&mut app, "Image answer", FIVE_SECONDS)?;

    let requests = server.requests();
    let upload = requests
        .iter()
        .find(|request| request.path == "/anthropic/v1/files")
        .expect("upload request");
    assert_eq!(
        upload.headers.get("x-api-key").map(String::as_str),
        Some("sk-upload")
    );
    assert_eq!(
        upload.headers.get("anthropic-beta").map(String::as_str),
        Some("files-api-2025-04-14")
    );
    let message = requests
        .iter()
        .find(|request| request.path == "/anthropic/v1/messages")
        .expect("message request");
    assert_eq!(
        message.headers.get("anthropic-beta").map(String::as_str),
        Some("files-api-2025-04-14")
    );
    let body = message.json();
    let text = serde_json::to_string(&body["messages"]).unwrap();
    assert!(text.contains("photo.png") || text.contains("file_mock_1"));
    assert!(text.contains("\"file_id\":\"file_mock_1\""));
    assert!(text.contains("\"type\":\"image\""));
    Ok(())
}

#[test]
fn stops_a_stream_and_continues_its_prefix() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                let mut events = vec![
                    sse_event(
                        "message_start",
                        serde_json::json!({
                            "type": "message_start",
                            "message": { "id": "m1", "model": "deepseek-flash" }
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
                    sse_event(
                        "content_block_delta",
                        serde_json::json!({
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": { "type": "text_delta", "text": "Partial" }
                        }),
                    ),
                ];
                let mut chunks: Vec<(u64, String)> = events.drain(..).map(|e| (0, e)).collect();
                chunks.push((
                    4000,
                    sse_event(
                        "content_block_stop",
                        serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                    ),
                ));
                chunks.push((
                    0,
                    sse_event(
                        "message_stop",
                        serde_json::json!({ "type": "message_stop" }),
                    ),
                ));
                return MockReply::sse_chunks(chunks);
            }
            return sse_chunks(text_stream_events(&[" continued"], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-stop", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Stop test")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Partial", FIVE_SECONDS)?;
    app.press("label:Stop")?;
    app.wait_for("role:button[Continue]")?;
    assert!(app.screen().texts().iter().any(|text| text.contains("Partial")));
    app.press("role:button[Continue]")?;
    wait_text(&mut app, "Partial continued", FIVE_SECONDS)?;
    let posts = server
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .collect::<Vec<_>>();
    assert_eq!(posts.len(), 2);
    let second = posts[1].json();
    let messages = second["messages"].as_array().expect("messages");
    let last = messages.last().expect("last message");
    assert_eq!(last["role"], "assistant");
    assert_eq!(last["content"][0]["type"], "text");
    assert_eq!(last["content"][0]["text"], "Partial");
    Ok(())
}

#[test]
fn switching_origin_keeps_history_and_new_requests_use_new_origin_and_key() -> Result<(), String> {
    let server1 = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&["First answer"], Some("First chat")));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let server2 = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&["Second answer"], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server1, "key-one", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "First question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "First answer", FIVE_SECONDS)?;
    wait_text(&mut app, "First chat", FIVE_SECONDS)?;

    app.press("role:button[Settings]")?;
    app.press("text:Data")?;
    app.wait_for("id:api-origin-input")?;
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", &server2.origin)?;
    app.press_key("enter")?;
    app.wait_for("id:api-key-input")?;
    close_settings(&mut app)?;
    wait_text(&mut app, "First chat", FIVE_SECONDS)?;
    wait_text(&mut app, "First answer", FIVE_SECONDS)?;
    assert_eq!(server2.requests().len(), 0);

    app.press("role:button[Settings]")?;
    app.press("text:Data")?;
    app.wait_for("id:api-key-input")?;
    app.type_text("id:api-key-input", "key-two")?;
    app.press_key("enter")?;
    app.wait_for_gone("id:api-key-input", FIVE_SECONDS)?;
    close_settings(&mut app)?;

    app.type_text("text:Enter a message", "Second question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Second answer", FIVE_SECONDS)?;
    wait_text(&mut app, "First question", FIVE_SECONDS)?;

    let requests2 = server2
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .collect::<Vec<_>>();
    assert_eq!(requests2.len(), 1);
    assert_eq!(
        requests2[0].headers.get("x-api-key").map(String::as_str),
        Some("key-two")
    );
    let body = requests2[0].json();
    let messages = body["messages"].as_array().expect("messages");
    let text = serde_json::to_string(messages).unwrap();
    assert!(text.contains("First question"));
    assert!(text.contains("First answer"));
    assert!(text.contains("Second question"));
    assert_eq!(server1.requests().iter().filter(|r| r.method == "POST").count(), 1);
    Ok(())
}

#[test]
fn opens_search_results_in_the_side_panel() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let events = vec![
                sse_event(
                    "message_start",
                    serde_json::json!({
                        "type": "message_start",
                        "message": { "id": "m-search", "model": "deepseek-flash" }
                    }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 0,
                        "content_block": {
                            "type": "server_tool_use",
                            "id": "search-1",
                            "name": "deepseek_web_search",
                            "kind": "search",
                            "input": {
                                "action": "search",
                                "queries": ["rust language", "nsh docs"]
                            }
                        }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 1,
                        "content_block": {
                            "type": "web_search_tool_result",
                            "tool_use_id": "search-1",
                            "kind": "search",
                            "content": [{
                                "type": "web_search_result",
                                "url": "https://www.rust-lang.org/",
                                "title": "Rust Programming Language",
                                "snippet": "A language empowering everyone",
                                "site_name": "rust-lang.org",
                                "site_icon": null,
                                "page_age": "2025-01-02T12:00:00Z"
                            }]
                        }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 1 }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 2,
                        "content_block": { "type": "text", "text": "" }
                    }),
                ),
                sse_event(
                    "content_block_delta",
                    serde_json::json!({
                        "type": "content_block_delta",
                        "index": 2,
                        "delta": {
                            "type": "text_delta",
                            "text": "Rust is fast.[citation:1]"
                        }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 2 }),
                ),
                sse_event(
                    "message_delta",
                    serde_json::json!({
                        "type": "message_delta",
                        "delta": { "stop_reason": "end_turn" }
                    }),
                ),
                sse_event(
                    "message_stop",
                    serde_json::json!({ "type": "message_stop" }),
                ),
            ];
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-search", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "What is Rust?")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Rust is fast.", FIVE_SECONDS)?;
    app.wait_for("text:Read 1 web page")?;
    app.wait_for("text:1 web page")?;

    app.press("text:Read 1 web page")?;
    app.wait_for("text:Search results")?;
    app.wait_for("text:Rust Programming Language")?;
    app.wait_for("text:A language empowering everyone")?;
    app.wait_for("text:rust-lang.org")?;
    app.wait_for("text:2025/01/02")?;

    app.press("text:Read 1 web page")?;
    app.wait_for_gone("text:Search results", FIVE_SECONDS)?;

    app.press("text:1 web page")?;
    app.wait_for("text:Search results")?;
    app.wait_for("text:Rust Programming Language")?;
    app.press("label:Close")?;
    app.wait_for_gone("text:Search results", FIVE_SECONDS)?;
    Ok(())
}

#[test]
fn source_card_keeps_its_badge_visible_with_long_text() -> Result<(), String> {
    const LONG_SITE: &str =
        "Squeex Twitch Stats - Average Viewers, Followers & Growth Charts for Streamers";
    const LONG_TITLE: &str = "xQc viewership - averages, peaks and hours watched - StreamerVitals";
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let events = vec![
                sse_event(
                    "message_start",
                    serde_json::json!({
                        "type": "message_start",
                        "message": { "id": "m-long", "model": "deepseek-flash" }
                    }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 0,
                        "content_block": {
                            "type": "server_tool_use",
                            "id": "search-1",
                            "name": "deepseek_web_search",
                            "kind": "search",
                            "input": { "action": "search", "queries": ["xqc twitch stats"] }
                        }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 0 }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 1,
                        "content_block": {
                            "type": "web_search_tool_result",
                            "tool_use_id": "search-1",
                            "kind": "search",
                            "content": [{
                                "type": "web_search_result",
                                "url": "https://streamervitals.example/xqc",
                                "title": LONG_TITLE,
                                "snippet": "# xQc Twitch stats - Highest tracked viewers - 105.1K ## Viewership - last 1 year measured from periodic samples",
                                "site_name": LONG_SITE,
                                "site_icon": null,
                                "page_age": null
                            }]
                        }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 1 }),
                ),
                sse_event(
                    "content_block_start",
                    serde_json::json!({
                        "type": "content_block_start",
                        "index": 2,
                        "content_block": { "type": "text", "text": "" }
                    }),
                ),
                sse_event(
                    "content_block_delta",
                    serde_json::json!({
                        "type": "content_block_delta",
                        "index": 2,
                        "delta": { "type": "text_delta", "text": "Here you go." }
                    }),
                ),
                sse_event(
                    "content_block_stop",
                    serde_json::json!({ "type": "content_block_stop", "index": 2 }),
                ),
                sse_event(
                    "message_delta",
                    serde_json::json!({
                        "type": "message_delta",
                        "delta": { "stop_reason": "end_turn" }
                    }),
                ),
                sse_event(
                    "message_stop",
                    serde_json::json!({ "type": "message_stop" }),
                ),
            ];
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-long", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "xqc viewers")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Here you go.", FIVE_SECONDS)?;
    app.press("text:1 web page")?;
    app.wait_for("text:Search results")?;
    app.wait_for("text:xQc viewership - averages, peaks and hours watched - StreamerVitals")?;

    let nodes = app.screen().layout_nodes().to_vec();
    let node = |id: &str| {
        nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
    };
    let meta = node("source-card-meta").ok_or("missing source meta")?;
    let site = node("source-card-site").ok_or("missing source site name")?;
    let badge = node("source-card-badge").ok_or("missing source badge")?;
    let title = node("source-card-title").ok_or("missing source title")?;
    let snippet = node("source-card-snippet").ok_or("missing source snippet")?;
    let meta_right = meta.bounds.origin.x.0 + meta.bounds.size.width.0;
    let badge_right = badge.bounds.origin.x.0 + badge.bounds.size.width.0;
    let site_right = site.bounds.origin.x.0 + site.bounds.size.width.0;
    assert!(
        badge_right <= meta_right + 0.5,
        "badge ({badge_right}) stays inside the meta row ({meta_right})"
    );
    assert!(
        site_right <= badge.bounds.origin.x.0 + 0.5,
        "site name ({site_right}) stops before the badge ({})",
        badge.bounds.origin.x.0
    );
    for (name, node) in [("title", title), ("snippet", snippet)] {
        let right = node.bounds.origin.x.0 + node.bounds.size.width.0;
        assert!(
            right <= meta_right + 0.5,
            "{name} ({right}) stays inside the card ({meta_right})"
        );
    }
    Ok(())
}

#[test]
fn scroll_nav_appears_with_two_turns_and_jumps_to_a_question() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let tag = if index == 0 { "FIRST" } else { "SECOND" };
            let title = if index == 0 { Some("NavChatTitle") } else { None };
            let parts = [
                format!("{tag}ANSWER\n\n"),
                "filler ".repeat(600),
                format!("\n\n{tag}TAIL"),
            ];
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            return sse_chunks(text_stream_events(&refs, title));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    // A desktop surface, so hovering the rail can expand it.
    let mut config = desktop_config();
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-nav", &mut app)?;
    close_settings(&mut app)?;

    app.type_text(
        "text:Enter a message",
        "First question that is quite long and overflows the rail title area",
    )?;
    app.press("label:Send")?;
    wait_text(&mut app, "FIRSTTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    // One user turn: no rail yet.
    assert!(
        !app.screen()
            .matches("id:scroll-nav-list")
            .unwrap_or(false)
    );

    app.type_text("id:composer-input", "Second question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "SECONDTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.wait_until("second reply anchored at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "SECONDANSWER")
    })?;
    app.wait_for("id:scroll-nav-list")?;
    // The long first title must shrink into the rail, not spill out of it.
    app.wait_until("nav title fits the rail", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("First question"))
                && (250.0..450.0).contains(&node.bounds.origin.y.0)
                && node.bounds.origin.x.0 >= 940.0
                && node.bounds.size.width.0 <= 210.0
        })
    })?;

    // Hovering the rail expands it; its rows then take the press and jump
    // the message list back to the first question.
    app.hover("label:Conversation outline")?;
    app.press("label:First question that is quite long and overflows the rail title area")?;
    app.wait_until("first question at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "First question")
    })?;
    Ok(())
}

#[test]
fn terminal_scroll_nav_opens_an_overlay_and_jumps_to_a_question() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let tag = if index == 0 { "FIRST" } else { "SECOND" };
            let parts = [
                format!("{tag}ANSWER\n\n"),
                "filler ".repeat(600),
                format!("\n\n{tag}TAIL"),
            ];
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            return sse_chunks(text_stream_events(&refs, None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut config = desktop_config();
    config.viewport = Size::new(Points(960.0), Points(600.0));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Terminal;
    config.environment.cell = Some(Size::new(Points(8.0), Points(16.0)));
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-terminal-nav", &mut app)?;
    close_settings(&mut app)?;

    app.type_text("id:composer-input", "First terminal question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "FIRSTTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.type_text("id:composer-input", "Second terminal question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "SECONDTAIL", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;

    app.wait_until("rail visible in a compact terminal", FIVE_SECONDS, |screen| {
        screen
            .layout_nodes()
            .iter()
            .any(|node| {
                node.test_id.as_deref() == Some("message-list")
                    && node.bounds.size.width.0 < 768.0
            })
            && screen.matches("id:scroll-nav-toggle").unwrap_or(false)
    })?;
    app.wait_until("collapsed position counter", FIVE_SECONDS, |screen| {
        screen.texts().iter().any(|text| text.trim() == "2/2")
            && !screen.matches("id:scroll-nav-list").unwrap_or(false)
    })?;
    app.hover("id:scroll-nav-toggle")?;
    app.wait_for("id:scroll-nav-list")?;
    // Moving from the counter onto the card keeps it open.
    app.hover("id:scroll-nav-list")?;
    app.wait_for("id:scroll-nav-list")?;
    // Leaving both closes it at once, as the GUI rail does.
    app.hover("id:composer-input")?;
    assert!(
        !app.screen()
            .matches("id:scroll-nav-list")
            .unwrap_or(false),
        "the overlay closes immediately after the pointer leaves it"
    );
    app.hover("id:scroll-nav-toggle")?;
    app.wait_for("id:scroll-nav-list")?;
    app.press("label:First terminal question")?;
    app.wait_until("first question at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "First terminal question")
            && !screen.matches("id:scroll-nav-list").unwrap_or(false)
    })?;
    app.set_viewport(Size::new(Points(960.0), Points(200.0)))?;
    app.wait_until("rail visible in a short terminal", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.test_id.as_deref() == Some("message-list")
                && node.bounds.size.height.0 < 150.0
        }) && screen.matches("id:scroll-nav-toggle").unwrap_or(false)
    })?;
    Ok(())
}

#[test]
fn terminal_scroll_nav_scrolls_the_active_row_into_view_and_cancels() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let turn = posts_for_handler.fetch_add(1, Ordering::SeqCst) + 1;
            let text = format!("ANSWER{turn}TAIL");
            return sse_chunks(text_stream_events(&[text.as_str()], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut config = desktop_config();
    config.viewport = Size::new(Points(1280.0), Points(800.0));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Terminal;
    config.environment.cell = Some(Size::new(Points(8.0), Points(16.0)));
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-terminal-nav-long", &mut app)?;
    close_settings(&mut app)?;

    for turn in 1..=14 {
        app.wait_until("send ready", FIVE_SECONDS, |screen| {
            screen.matches("label:Send").unwrap_or(false)
        })?;
        app.type_text("id:composer-input", &format!("Question {turn}"))?;
        app.press("label:Send")?;
        wait_text(&mut app, &format!("ANSWER{turn}TAIL"), FIVE_SECONDS)?;
    }
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.wait_until("last question active", FIVE_SECONDS, |screen| {
        screen.texts().iter().any(|text| text.trim() == "14/14")
    })?;

    app.set_viewport(Size::new(Points(1280.0), Points(320.0)))?;
    app.wait_until("terminal resized", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.test_id.as_deref() == Some("message-list")
                && node.bounds.size.height.0 <= 260.0
        })
    })?;
    app.press("id:scroll-nav-toggle")?;
    app.wait_for("id:scroll-nav-list")?;
    app.wait_until("active row in the overlay viewport", FIVE_SECONDS, |screen| {
        let nodes = screen.layout_nodes();
        let Some(list) = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("scroll-nav-list"))
        else {
            return false;
        };
        let bounds = list.bounds;
        nodes.iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("Question 14"))
                && node.bounds.origin.x.0 >= bounds.origin.x.0 - 0.5
                && node.bounds.origin.y.0 >= bounds.origin.y.0 - 0.5
                && node.bounds.origin.x.0 + node.bounds.size.width.0
                    <= bounds.origin.x.0 + bounds.size.width.0 + 0.5
                && node.bounds.origin.y.0 + node.bounds.size.height.0
                    <= bounds.origin.y.0 + bounds.size.height.0 + 0.5
        })
    })?;
    app.press_key("escape")?;
    app.wait_for_gone("id:scroll-nav-list", FIVE_SECONDS)?;
    Ok(())
}

#[test]
fn recycled_message_actions_target_the_current_message() -> Result<(), String> {
    fn long_answer(tail: &str) -> String {
        let mut text = String::new();
        for _ in 0..40 {
            text.push_str(
                "A long paragraph of the answer that keeps going with several words in it.\n\n",
            );
        }
        text.push_str(tail);
        text
    }
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let events = match index {
                0 => text_stream_events(&["ALPHA answer"], None),
                1 => text_stream_events(&[&long_answer("BRAVOTAIL")], None),
                2 => text_stream_events(&[&long_answer("CHARLIETAIL")], None),
                _ => text_stream_events(&["RENEWED answer"], None),
            };
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-recycle", &mut app)?;
    close_settings(&mut app)?;

    app.type_text("text:Enter a message", "First question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "ALPHA answer", FIVE_SECONDS)?;
    for (question, tail) in [
        ("Second question", "BRAVOTAIL"),
        ("Third question", "CHARLIETAIL"),
    ] {
        app.wait_until("send ready", FIVE_SECONDS, |screen| {
            screen.matches("label:Send").unwrap_or(false)
        })?;
        app.type_text("id:composer-input", question)?;
        app.press("label:Send")?;
        wait_text(&mut app, tail, FIVE_SECONDS)?;
    }

    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.scroll("id:message-list", Points(100000.0))?;
    app.wait_until("tail in view", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("CHARLIETAIL"))
                && (0.0..800.0).contains(&node.bounds.origin.y.0)
        })
    })?;
    app.scroll("id:message-list", Points(-100000.0))?;
    app.wait_until("first reply back in view", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("ALPHA answer"))
                && (0.0..800.0).contains(&node.bounds.origin.y.0)
        })
    })?;

    app.press("role:button[Regenerate] >> nth=0")?;
    wait_text(&mut app, "RENEWED answer", FIVE_SECONDS)?;
    wait_text(&mut app, "2 / 2", FIVE_SECONDS)?;

    let requests = server.requests();
    let last = requests
        .iter()
        .rev()
        .find(|request| request.method == "POST" && request.path == "/anthropic/v1/messages")
        .expect("regenerate request");
    let body = last.json();
    let messages = body["messages"].as_array().expect("messages");
    assert!(
        messages
            .iter()
            .any(|message| message["role"] == "user" && message["content"] == "First question"),
        "{body}"
    );
    assert!(
        !messages.iter().any(|message| {
            message["role"] == "user"
                && (message["content"] == "Second question"
                    || message["content"] == "Third question")
        }),
        "regenerate targeted another message: {body}"
    );
    Ok(())
}

#[test]
fn back_to_bottom_button_jumps_from_anchored_reply_to_tail() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let parts = [
                "BOTTOMFIRST\n\n".to_string(),
                "filler ".repeat(600),
                "\n\nBOTTOMTAIL".to_string(),
            ];
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            return sse_chunks(text_stream_events(&refs, None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-bottom", &mut app)?;
    close_settings(&mut app)?;
    // Nothing to scroll back to on the welcome screen.
    assert!(
        !app.screen()
            .matches("label:Back to bottom")
            .unwrap_or(false)
    );

    app.type_text("text:Enter a message", "Long reply please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "BOTTOMTAIL", FIVE_SECONDS)?;
    app.wait_until("reply anchored at top", FIVE_SECONDS, move |screen| {
        reply_at_top(&screen.layout_nodes(), "BOTTOMFIRST")
    })?;
    // Anchored at the reply's top with the tail off-screen, the floating
    // button offers the jump back down.
    app.wait_for("label:Back to bottom")?;
    // A 34px circle right-aligned with the composer, like the web
    // original, so it stays clear of the message text.
    app.wait_until("button right-aligned with composer", FIVE_SECONDS, |screen| {
        let nodes = screen.layout_nodes();
        let button = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("scroll-to-bottom-button"));
        let composer = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("composer-input"));
        match (button, composer) {
            (Some(button), Some(composer)) => {
                let right = |x: f32, w: f32| x + w;
                button.bounds.size.width.0 == 34.0
                    && button.bounds.size.height.0 == 34.0
                    && (right(button.bounds.origin.x.0, button.bounds.size.width.0)
                        - right(
                            composer.bounds.origin.x.0,
                            composer.bounds.size.width.0,
                        ))
                    .abs()
                    <= 1.0
            }
            _ => false,
        }
    })?;
    app.press("label:Back to bottom")?;
    app.wait_until("tail in view", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("BOTTOMTAIL"))
                && (200.0..820.0).contains(&node.bounds.origin.y.0)
        })
    })?;
    app.wait_for_gone("label:Back to bottom", FIVE_SECONDS)?;
    Ok(())
}

#[test]
fn switching_sessions_shows_each_chat_and_hides_the_other() -> Result<(), String> {
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let events = if index == 0 {
                text_stream_events(&["First reply"], Some("First chat"))
            } else {
                text_stream_events(&["Second reply"], Some("Second chat"))
            };
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-chat", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "First question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "First reply", FIVE_SECONDS)?;
    wait_text(&mut app, "First chat", FIVE_SECONDS)?;

    app.press("New chat")?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Second question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Second reply", FIVE_SECONDS)?;
    wait_text(&mut app, "Second chat", FIVE_SECONDS)?;

    // Both chats stay mounted; only the active one is shown (and in the
    // screen tree), so switching back needs no reload.
    app.press("label:First chat")?;
    wait_text(&mut app, "First reply", FIVE_SECONDS)?;
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Second reply")),
        "the second chat must not show while the first is active"
    );

    app.press("label:Second chat")?;
    wait_text(&mut app, "Second reply", FIVE_SECONDS)?;
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("First reply")),
        "the first chat must not show while the second is active"
    );
    Ok(())
}

#[test]
fn switching_back_opens_at_the_last_messages_not_the_first() -> Result<(), String> {
    fn long_answer(tail: &str) -> String {
        let mut text = String::new();
        for _ in 0..50 {
            text.push_str("A long paragraph of the answer that keeps going with several words in it.\n\n");
        }
        text.push_str(tail);
        text
    }
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            let events = if index == 0 {
                text_stream_events(&[&long_answer("FIRSTTAILMARKER")], Some("First chat"))
            } else {
                text_stream_events(&[&long_answer("SECONDTAILMARKER")], Some("Second chat"))
            };
            return sse_chunks(events);
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-chat", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "First question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "FIRSTTAILMARKER", FIVE_SECONDS)?;
    wait_text(&mut app, "First chat", FIVE_SECONDS)?;

    app.press("New chat")?;
    app.wait_for("How can I help you?")?;
    app.type_text("text:Enter a message", "Second question")?;
    app.press("label:Send")?;
    wait_text(&mut app, "SECONDTAILMARKER", FIVE_SECONDS)?;
    wait_text(&mut app, "Second chat", FIVE_SECONDS)?;

    // Back to the first (already loaded) chat: the viewport must be at
    // its end, tail marker visible, first question scrolled off.
    app.press("label:First chat")?;
    app.wait_until("first chat tail in viewport", FIVE_SECONDS, |screen| {
        screen.layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("FIRSTTAILMARKER"))
                && (0.0..800.0).contains(&node.bounds.origin.y.0)
        })
    })?;
    assert!(
        !app.screen().layout_nodes().iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text.contains("First question"))
                && (0.0..800.0).contains(&node.bounds.origin.y.0)
        }),
        "the first question must be scrolled off after switching back"
    );
    // And exactly at the end: the footer's measured height grows the content
    // after the opening jump, and nothing may be left to scroll.
    let err = app
        .scroll("id:message-list", Points(200.0))
        .expect_err("the list opened above the end");
    assert!(err.contains("cannot scroll"), "{err}");
    Ok(())
}

/// The content box of the cell whose text is exactly `needle`.
fn cell_content(nodes: &[LayoutNode], needle: &str) -> Option<(f32, f32)> {
    nodes.iter().find_map(|node| {
        let text = node.text.as_ref()?;
        (text.text.text == needle).then_some((text.content.origin.x.0, text.content.origin.y.0))
    })
}

#[test]
fn renders_markdown_table_to_expected_widths() -> Result<(), String> {
    const TABLE: &str = "| Name | Age | City | Job |\n\
        | --- | --- | --- | --- |\n\
        | Alice | 28 | Beijing | Engineer |\n\
        | Bob | 34 | Shanghai | Designer |\n\
        | Carol | 25 | Guangzhou | PM |";
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&[TABLE], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-table", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "Table please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Alice", FIVE_SECONDS)?;

    // The desktop message content is 840 - 2 * 44 = 752px wide. This table
    // fits naturally, so its columns stretch proportionally to fill it
    // (158/148/232/214px) and rows pitch 46px (10 padding + 25 line +
    // 10 padding + 1 rule).
    let near = |value: f32, expected: f32| (value - expected).abs() <= 2.0;
    let laid_out = |nodes: &[LayoutNode]| -> bool {
        let Some((name_x, name_y)) = cell_content(nodes, "Name") else {
            return false;
        };
        let xs: Vec<f32> = ["Age", "City", "Job"]
            .iter()
            .filter_map(|needle| {
                cell_content(nodes, needle)
                    .filter(|&(_, y)| near(y, name_y))
                    .map(|(x, _)| x)
            })
            .collect();
        if xs.len() != 3 {
            return false;
        }
        let column_ok = near(xs[0] - name_x, 158.0)
            && near(xs[1] - name_x, 306.0)
            && near(xs[2] - name_x, 538.0);
        let row_pitch = cell_content(nodes, "Alice").map(|(_, y)| y - name_y);
        let toolbar_ok = nodes.iter().any(|node| {
            node.text
                .as_ref()
                .is_some_and(|text| text.text.text == "Table")
        });
        column_ok && row_pitch.is_some_and(|pitch| near(pitch, 46.0)) && toolbar_ok
    };
    app.wait_until("table at expected widths", FIVE_SECONDS, move |screen| {
        laid_out(&screen.layout_nodes())
    })?;
    app.press("label:Fullscreen")?;
    app.wait_for("id:markdown-preview")?;
    app.press("label:Close")?;
    app.wait_for_gone("id:markdown-preview", FIVE_SECONDS)?;
    Ok(())
}

#[test]
fn overflowing_markdown_table_keeps_toolbar_fixed() -> Result<(), String> {
    const TABLE: &str = "| Code | Course | Date | Time | Place | Note |\n\
        | --- | --- | --- | --- | --- | --- |\n\
        | DEMO-101 | Introduction to Sample Data Analysis and Reporting | 2030-01-15 10:00 | 02:00 | Example Hall A | On campus |\n\
        | DEMO-202 | Applied Example Systems Engineering Practice | 2030-01-22 09:45 | 02:00 | Example Building B | Online |\n\
        | DEMO-303 | Practical Test Cases for User Interface Layout | 2030-01-29 09:45 | 02:00 | Example Building B | Online |";
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&[TABLE], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-wide-table", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "Wide table please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "DEMO-101", FIVE_SECONDS)?;

    let laid_out = |nodes: &[LayoutNode]| -> bool {
        let find_text = |needle: &str| {
            nodes.iter().find(|node| {
                node.text
                    .as_ref()
                    .is_some_and(|text| text.text.text == needle)
            })
        };
        let Some(scroll) = nodes.iter().find(|node| {
            node.scroll.as_ref().is_some_and(|scroll| {
                scroll.horizontal && scroll.content_size.is_some_and(|size| size.width.0 > 752.5)
            }) && (node.bounds.size.width.0 - 752.0).abs() <= 2.0
        }) else {
            return false;
        };
        let Some(title) = find_text("Table") else {
            return false;
        };
        let Some(header) = find_text("Course") else {
            return false;
        };
        let is_descendant = |mut id, ancestor| {
            for _ in 0..nodes.len() {
                if id == ancestor {
                    return true;
                }
                let Some(node) = nodes.iter().find(|node| node.id == id) else {
                    return false;
                };
                if node.parent == id {
                    return false;
                }
                id = node.parent;
            }
            false
        };
        !is_descendant(title.id, scroll.id) && is_descendant(header.id, scroll.id)
    };
    app.wait_until("wide table toolbar fixed", FIVE_SECONDS, move |screen| {
        laid_out(&screen.layout_nodes())
    })?;
    Ok(())
}

#[test]
fn renders_code_block_with_header_and_fullscreen_view() -> Result<(), String> {
    const REPLY: &str = r#"```rust
fn main() {
    let answer = 42;
    println!("{}", answer);
}
```"#;
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&[REPLY], None));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-code", &mut app)?;
    close_settings(&mut app)?;
    app.type_text("text:Enter a message", "Code please")?;
    app.press("label:Send")?;
    wait_text(&mut app, "fn main()", FIVE_SECONDS)?;

    assert!(app.screen().matches("id:markdown-preview") != Ok(true));
    app.press("label:Fullscreen")?;
    app.wait_for("id:markdown-preview")?;
    let lined_up = |nodes: &[LayoutNode]| -> bool {
        let Some(lines) = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("code-preview-lines"))
        else {
            return false;
        };
        let numbers: Vec<&str> = nodes
            .iter()
            .filter(|node| node.parent == lines.id)
            .filter_map(|node| node.text.as_ref())
            .map(|text| text.text.text.as_str())
            .collect();
        numbers == ["1\n2\n3\n4"]
    };
    app.wait_until("code fullscreen line numbers", FIVE_SECONDS, move |screen| {
        lined_up(&screen.layout_nodes())
    })?;
    app.press("label:Close")?;
    app.wait_for_gone("id:markdown-preview", FIVE_SECONDS)?;
    Ok(())
}

#[test]
fn sent_bubble_flies_from_composer_without_under_reduce_motion() -> Result<(), String> {
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return sse_chunks(text_stream_events(&["Flight reply"], Some("Flight chat")));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut config = desktop_config();
    config.clock = nsh_core::time::Clock::manual(std::time::SystemTime::now());
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-flight", &mut app)?;
    close_settings(&mut app)?;

    app.pause_clock()?;
    app.type_text("text:Enter a message", "Flight bubble")?;
    app.press("label:Send")?;
    app.wait_for("id:send-flight-bubble")?;
    assert!(app.screen().matches("id:send-flight-bubble") == Ok(true));
    app.resume_clock()?;
    app.wait(Duration::from_millis(1600))?;
    app.wait_for_gone("id:send-flight-bubble", FIVE_SECONDS)?;
    wait_text(&mut app, "Flight reply", FIVE_SECONDS)?;
    wait_text(&mut app, "Flight bubble", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;

    app.press("New chat")?;
    app.wait_for("How can I help you?")?;
    app.set_environment("reduce motion", |environment| {
        environment.reduce_motion = true;
    })?;
    app.type_text("text:Enter a message", "Still here")?;
    app.press("label:Send")?;
    assert!(app.screen().matches("id:send-flight-bubble") != Ok(true));
    wait_text(&mut app, "Flight reply", FIVE_SECONDS)?;
    wait_text(&mut app, "Still here", FIVE_SECONDS)?;
    Ok(())
}
