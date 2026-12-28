mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use support::{
    MockReply, MockServer,
    db::open_version_one_db,
    desktop::{FIVE_SECONDS, close_settings, configure, start_desktop as start, wait_text},
    text_stream_events,
};

fn seed_database(dir: &std::path::Path, now: i64) {
    let conn = open_version_one_db(dir);
    conn.execute(
        "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["chat-1", "Old Title", now - 10_000, now - 10_000, Some("u1")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            "chat-1",
            "u1",
            0,
            Option::<String>::None,
            Some("a1"),
            "user",
            now - 10_000,
            serde_json::json!({
                "role": "user",
                "id": "u1",
                "created_at": now - 10_000,
                "content": "How do I sort a Vec in Rust?",
                "files": []
            })
            .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            "chat-1",
            "a1",
            1,
            Some("u1"),
            Option::<String>::None,
            "assistant",
            now - 9_000,
            serde_json::json!({
                "role": "assistant",
                "id": "a1",
                "created_at": now - 9_000,
                "model": "deepseek-flash",
                "status": "done",
                "blocks": [
                    { "type": "text", "text": "Use vec.sort() or vec.sort_by()." }
                ]
            })
            .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["empty-1", "Empty Chat", now - 20_000, now - 20_000, Option::<String>::None],
    )
    .unwrap();
}

fn title_in_db(dir: &std::path::Path, id: &str) -> Option<String> {
    let conn = rusqlite::Connection::open(dir.join("chat.sqlite3")).unwrap();
    conn.query_row(
        "SELECT title FROM sessions WHERE id = ?1",
        rusqlite::params![id],
        |row| row.get::<_, String>(0),
    )
    .ok()
}

fn sse_chunks(events: Vec<String>) -> MockReply {
    MockReply::sse_chunks(events.into_iter().map(|event| (0, event)).collect())
}

#[test]
fn auto_renames_session_from_menu_handles_empty_and_errors_and_persists() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    seed_database(dir.path(), now);

    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let index = posts_for_handler.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                return sse_chunks(text_stream_events(&["\"Rust ", "Vec Sorting\""], None));
            }
            return MockReply::error(500, "boom");
        }
        MockReply::status_json(404, serde_json::json!({}))
    });

    {
        let mut app = start();
        configure(&server, "sk-auto", &mut app)?;
        close_settings(&mut app)?;

        // 1. Auto rename a session with content.
        app.wait_for("label:Old Title")?;
        app.press("label:Old Title")?;
        app.wait_for("label:More")?;
        app.press("label:More")?;
        app.wait_for("text:Auto rename")?;
        app.press("text:Auto rename")?;

        wait_text(&mut app, "Rust Vec Sorting", FIVE_SECONDS)?;
        app.wait_until("title persisted", FIVE_SECONDS, |_| {
            title_in_db(dir.path(), "chat-1").as_deref() == Some("Rust Vec Sorting")
        })?;

        let post_requests: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|req| req.method == "POST")
            .collect();
        assert_eq!(post_requests.len(), 1);
        let body = post_requests[0].json();
        assert_eq!(body["model"], "deepseek-flash");
        assert_eq!(body["thinking"], serde_json::json!({ "type": "disabled" }));
        assert_eq!(body["tools"], serde_json::json!([]));
        assert!(
            body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("How do I sort a Vec in Rust?")
        );

        // 2. Auto rename an empty session shows toast and sends no request.
        app.press("label:Empty Chat")?;
        app.wait_for("label:More")?;
        app.press("label:More")?;
        app.wait_for("text:Auto rename")?;
        app.press("text:Auto rename")?;
        wait_text(&mut app, "Auto rename failed. Please try again.", FIVE_SECONDS)?;
        assert_eq!(posts.load(Ordering::SeqCst), 1);

        // 3. Server error keeps the existing title and shows a toast.
        app.press("label:Rust Vec Sorting")?;
        app.wait_for("label:More")?;
        app.press("label:More")?;
        app.wait_for("text:Auto rename")?;
        app.press("text:Auto rename")?;
        wait_text(&mut app, "Server busy, please try again later", FIVE_SECONDS)?;
        assert_eq!(title_in_db(dir.path(), "chat-1").as_deref(), Some("Rust Vec Sorting"));

        std::thread::sleep(Duration::from_millis(150));
        drop(app);
    }

    // 4. Persisted title survives restart.
    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.wait_for("label:Rust Vec Sorting")?;
    Ok(())
}
