mod support;

use support::{
    MockReply, MockServer, text_stream_events,
    desktop::{FIVE_SECONDS, close_settings, configure, start_desktop as start, wait_text},
};

#[test]
fn selects_persists_and_sends_thinking_effort() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let server = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return MockReply::sse_chunks(
                text_stream_events(&["Effort recorded"], None)
                    .into_iter()
                    .map(|event| (0, event))
                    .collect(),
            );
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut app = start();
    configure(&server, "sk-effort", &mut app)?;
    close_settings(&mut app)?;
    app.wait_for("How can I help you?")?;

    assert!(!app.screen().matches("id:thinking-effort-trigger").unwrap_or(false));

    app.press("label:Think")?;
    app.wait_for("id:thinking-effort-trigger")?;
    app.wait_for("label:Thinking effort: High")?;

    app.press("id:thinking-effort-trigger")?;
    app.wait_for("text:Thinking effort")?;
    app.wait_for("text:Low")?;
    app.wait_for("text:Max")?;
    app.wait_for("text:Balanced, for everyday tasks")?;

    app.press("text:Max")?;
    app.wait_for("label:Thinking effort: Max")?;

    app.press("id:thinking-effort-trigger")?;
    app.wait_for("text:Deeper, for complex tasks")?;
    app.press_key("escape")?;
    app.wait_for_gone("text:Deeper, for complex tasks", FIVE_SECONDS)?;

    app.type_text("id:composer-input", "Think carefully")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Effort recorded", FIVE_SECONDS)?;
    let requests = server.requests();
    let message_request = requests
        .iter()
        .find(|request| request.method == "POST" && request.path == "/anthropic/v1/messages")
        .expect("message request");
    let body = message_request.json();
    assert_eq!(body["thinking"]["type"], "enabled");
    assert_eq!(body["output_config"]["effort"], "max");

    app.press("label:Think")?;
    app.wait_for_gone("id:thinking-effort-trigger", FIVE_SECONDS)?;

    app.press("label:Think")?;
    app.wait_for("id:thinking-effort-trigger")?;
    app.wait_for("label:Thinking effort: Max")?;

    std::thread::sleep(std::time::Duration::from_millis(250));
    drop(app);
    std::thread::sleep(std::time::Duration::from_millis(250));

    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.wait_for("id:thinking-effort-trigger")?;
    app.wait_for("label:Thinking effort: Max")?;
    Ok(())
}
