mod support;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use support::db::open_version_one_db;
use support::desktop::{FIVE_SECONDS, start_desktop as start};

fn seed_database(dir: &std::path::Path, now: i64) {
    let conn = open_version_one_db(dir);
    for (id, title, offset) in [
        ("alpha", "Alpha chat", 10_000_i64),
        ("beta", "Beta chat", 20_000_i64),
    ] {
        conn.execute(
            "INSERT INTO sessions(id, title, created_at, updated_at, root_message_id) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, title, now - offset, now - offset, Option::<String>::None],
        )
        .unwrap();
    }
}

fn pinned_in_db(dir: &std::path::Path, id: &str) -> bool {
    let conn = rusqlite::Connection::open(dir.join("chat.sqlite3")).unwrap();
    conn.query_row(
        "SELECT pinned FROM sessions WHERE id = ?1",
        rusqlite::params![id],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .unwrap_or(false)
}

#[test]
fn pins_and_unpins_a_session_from_its_menu_and_persists_it() -> Result<(), String> {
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

    {
        let mut app = start();
        app.wait_for("How can I help you?")?;
        app.press("label:Close")?;
        app.wait_for_gone("text:API key", FIVE_SECONDS)?;
        app.wait_for("label:Alpha chat")?;
        assert!(!app.screen().matches("text:Pinned").unwrap_or(true));

        app.press("label:Alpha chat")?;
        app.wait_for("label:More")?;
        app.press("label:More")?;
        app.wait_for("text:Pin")?;
        app.press("text:Pin")?;
        app.wait_for("text:Pinned")?;
        app.wait_until("pin persisted", FIVE_SECONDS, |_| {
            pinned_in_db(dir.path(), "alpha")
        })?;
        app.press("label:More")?;
        app.wait_for("text:Unpin")?;
        std::thread::sleep(Duration::from_millis(200));
        drop(app);
    }

    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.press("label:Close")?;
    app.wait_for_gone("text:API key", FIVE_SECONDS)?;
    app.wait_for("text:Pinned")?;
    app.wait_for("label:Alpha chat")?;

    app.press("label:Alpha chat")?;
    app.wait_for("label:More")?;
    app.press("label:More")?;
    app.wait_for("text:Unpin")?;
    app.press("text:Unpin")?;
    app.wait_for_gone("text:Pinned", FIVE_SECONDS)?;
    app.wait_until("unpin persisted", FIVE_SECONDS, |_| {
        !pinned_in_db(dir.path(), "alpha")
    })?;
    Ok(())
}
