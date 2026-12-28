use nsh_testing::Headless;

mod support;

use support::db::open_version_one_db;
use support::desktop::{FIVE_SECONDS, start_desktop as start};
use support::mobile::start_mobile;

fn seed_version_one_database(dir: &std::path::Path) {
    let conn = open_version_one_db(dir);
    let now = 1_700_000_000_000_i64;
    conn.execute(
        "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["s_rust", "Rust Search Guide", now - 10_000, now - 2_000, Some("u1")],
    )
    .unwrap();
    let user_payload = serde_json::json!({
        "role": "user",
        "id": "u1",
        "created_at": now - 5_000,
        "content": "How do I search local chat history in Rust?",
        "files": [{
            "id": "f1",
            "server_id": null,
            "image_size_checked": false,
            "name": "notes.pdf",
            "size": 128,
            "is_image": false,
            "mime_type": "application/pdf"
        }],
        "parent_id": null,
        "selected_child_id": "a1"
    })
    .to_string();
    conn.execute(
        "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params!["s_rust", "u1", 0, Option::<String>::None, Some("a1"), "user", now - 5_000, user_payload],
    )
    .unwrap();
    let assistant_payload = serde_json::json!({
        "role": "assistant",
        "id": "a1",
        "created_at": now - 4_000,
        "model": "deepseek-flash",
        "status": "done",
        "blocks": [
            { "type": "thinking", "thinking": "Consider trigram tokenizer for local search." },
            { "type": "text", "text": "Use a local full-text index for fast results.", "citations": [], "is_template": false }
        ],
        "parent_id": "u1",
        "selected_child_id": null
    })
    .to_string();
    conn.execute(
        "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params!["s_rust", "a1", 1, Some("u1"), Option::<String>::None, "assistant", now - 4_000, assistant_payload],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["s_note", "Unrelated Notes", now - 20_000, now - 15_000, Option::<String>::None],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["s_archive", "Archive Notes", now - 30_000, now - 25_000, Option::<String>::None],
    )
    .unwrap();
    for index in 0..25 {
        let timestamp = now - 10_000 - index as i64 * 1_000;
        let payload = serde_json::json!({
            "role": "user",
            "id": format!("p{index}"),
            "created_at": timestamp,
            "content": format!("pagination entry {index}"),
            "files": [],
            "parent_id": null,
            "selected_child_id": null
        });
        conn.execute(
            "INSERT INTO messages(session_id, id, ordinal, parent_id, selected_child_id, role, created_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                "s_archive",
                format!("p{index}"),
                index as i64,
                Option::<String>::None,
                Option::<String>::None,
                "user",
                timestamp,
                payload.to_string()
            ],
        )
        .unwrap();
    }
}

fn search(app: &mut Headless, query: &str) -> Result<(), String> {
    app.clear("id:history-search-input")?;
    app.type_text("id:history-search-input", query)?;
    Ok(())
}

fn result_count(app: &Headless) -> usize {
    app.screen()
        .layout_nodes()
        .iter()
        .filter(|node| node.test_id.as_deref() == Some("history-search-result"))
        .count()
}

fn wait_result_count(app: &mut Headless, expected: usize) -> Result<(), String> {
    app.wait_until(
        &format!("{expected} search results"),
        FIVE_SECONDS,
        move |screen| {
            screen
                .layout_nodes()
                .iter()
                .filter(|node| node.test_id.as_deref() == Some("history-search-result"))
                .count()
                == expected
        },
    )
}

#[test]
fn searches_history_paginates_and_navigates_to_the_matching_message() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    seed_version_one_database(dir.path());
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.wait_for("id:api-origin-input")?;
    app.press("label:Close")?;
    app.wait_for_gone("id:api-origin-input", FIVE_SECONDS)?;
    app.wait_for("id:history-search-input")?;

    // Existing history is indexed during the schema migration, without thoughts.
    search(&mut app, "trigram")?;
    app.wait_for("No relevant results")?;
    assert_eq!(result_count(&app), 0);

    // Clicking a message result opens the session and highlights the message.
    search(&mut app, "history")?;
    wait_result_count(&mut app, 1)?;
    app.wait_for("label:/local chat history/")?;
    app.press("label:/local chat history/")?;
    app.wait_for_gone("id:history-search-results", FIVE_SECONDS)?;
    app.wait_for("How do I search local chat history in Rust?")?;
    app.wait_for("id:search-target-highlight")?;

    // A title hit opens the session without leaving a stale message highlight.
    search(&mut app, "Guide")?;
    wait_result_count(&mut app, 1)?;
    app.press("label:Rust Search Guide")?;
    app.wait_for_gone("id:history-search-results", FIVE_SECONDS)?;
    app.wait_for_gone("id:search-target-highlight", FIVE_SECONDS)?;

    // The first page offers earlier results and appends the next page.
    search(&mut app, "pagination")?;
    wait_result_count(&mut app, 20)?;
    app.wait_for("id:history-search-load-more")?;
    app.press("id:history-search-load-more")?;
    wait_result_count(&mut app, 25)?;
    app.wait_for_gone("id:history-search-load-more", FIVE_SECONDS)?;

    // Empty results show the empty state, and clearing returns to the session list.
    search(&mut app, "zzzz-no-match")?;
    app.wait_for("No relevant results")?;
    assert_eq!(result_count(&app), 0);
    app.press("label:Clear search")?;
    app.wait_for_gone("id:history-search-content", FIVE_SECONDS)?;
    app.wait_for("label:Rust Search Guide")?;
    drop(app);

    // Mobile reuses the sidebar search inside the drawer and closes it on navigation.
    let mut mobile = start_mobile();
    mobile.wait_for("How can I help you?")?;
    mobile.press("label:Open navigation")?;
    mobile.wait_for("id:mobile-drawer")?;
    mobile.wait_for("id:history-search-input")?;
    mobile.type_text("id:history-search-input", "local chat history")?;
    wait_result_count(&mut mobile, 1)?;
    mobile.press("label:/local chat history/")?;
    mobile.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;
    mobile.wait_for("How do I search local chat history in Rust?")?;
    mobile.wait_for("id:search-target-highlight")?;
    Ok(())
}
