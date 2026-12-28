mod support;

use std::time::Duration;

use nsh_core::{PasteEvent, PastedFile};
use support::{
    MockReply, MockServer, text_stream_events,
    desktop::{FIVE_SECONDS, close_settings, configure, start_desktop as start, wait_text},
};

#[test]
fn restores_state_across_restarts_and_origin_change_keeps_history() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let server1 = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/files" {
            return MockReply::json(serde_json::json!({
                "id": "file_persisted",
                "size_bytes": 5,
                "created_at": "0",
                "filename": "notes.txt",
                "mime_type": "text/plain"
            }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            return MockReply::sse_chunks(
                text_stream_events(&["Persisted answer"], Some("Persisted chat"))
                    .into_iter()
                    .map(|event| (0, event))
                    .collect(),
            );
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    {
        let mut app = start();
        configure(&server1, "sk-persist-one", &mut app)?;
        close_settings(&mut app)?;
        app.type_text("id:composer-input", "Remember me")?;
        app.press("label:Send")?;
        wait_text(&mut app, "Persisted answer", FIVE_SECONDS)?;
        wait_text(&mut app, "Persisted chat", FIVE_SECONDS)?;

        let mut paste = PasteEvent::default();
        paste.files = vec![PastedFile::new(
            "notes.txt",
            "text/plain",
            b"hello".to_vec(),
        )];
        app.paste("id:composer-input", &paste)?;
        app.wait_until(
            "attachment uploaded",
            FIVE_SECONDS,
            |screen| screen.enabled("label:Send").unwrap_or(false),
        )?;
        app.type_text("id:composer-input", "Unsent draft")?;
        std::thread::sleep(Duration::from_millis(500));
    }
    std::thread::sleep(Duration::from_millis(250));

    let files = std::fs::read_dir(dir.path().join("files"))
        .expect("files directory")
        .count();
    assert!(files >= 1, "attachment original was not stored");
    let conn = rusqlite::Connection::open(dir.path().join("chat.sqlite3")).unwrap();
    let drafts: i64 = conn
        .query_row("SELECT COUNT(*) FROM drafts", [], |row| row.get(0))
        .unwrap();
    assert!(drafts >= 1, "draft was not saved");

    let mut app2 = start();
    app2.wait_for("How can I help you?")?;
    app2.wait_for("Persisted chat")?;
    app2.press("label:Persisted chat")?;
    wait_text(&mut app2, "Persisted answer", FIVE_SECONDS)?;
    app2.wait_for("Remember me")?;
    app2.wait_for("Unsent draft")?;

    let server2 = MockServer::start(|request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    app2.press("role:button[Settings]")?;
    app2.press("text:Data")?;
    app2.wait_for("id:api-origin-input")?;
    app2.clear("id:api-origin-input")?;
    app2.type_text("id:api-origin-input", &server2.origin)?;
    app2.press_key("enter")?;
    app2.wait_for("id:api-key-input")?;
    close_settings(&mut app2)?;
    wait_text(&mut app2, "Persisted answer", FIVE_SECONDS)?;
    app2.wait_for("Unsent draft")?;
    std::thread::sleep(Duration::from_millis(200));
    drop(app2);
    std::thread::sleep(Duration::from_millis(250));

    let mut app3 = start();
    app3.wait_for("How can I help you?")?;
    app3.wait_for("id:api-key-input")?;
    app3.wait_for(&format!("text:{}", server2.origin))?;
    close_settings(&mut app3)?;
    app3.wait_for("Persisted chat")?;
    app3.press("label:Persisted chat")?;
    wait_text(&mut app3, "Persisted answer", FIVE_SECONDS)?;
    app3.wait_for("Remember me")?;
    app3.wait_for("Unsent draft")?;
    Ok(())
}
