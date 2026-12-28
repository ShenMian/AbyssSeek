use std::path::Path;

/// Opens `chat.sqlite3` inside `dir` and initializes the v1 schema for
/// migration and seeding integration tests.
pub fn open_version_one_db(dir: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(dir.join("chat.sqlite3")).unwrap();
    conn.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE sessions (
           id TEXT PRIMARY KEY,
           title TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL,
           root_message_id TEXT
         );
         CREATE INDEX sessions_updated_at ON sessions(updated_at DESC);
         CREATE TABLE messages (
           session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
           id TEXT NOT NULL,
           ordinal INTEGER NOT NULL,
           parent_id TEXT,
           selected_child_id TEXT,
           role TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           payload TEXT NOT NULL,
           PRIMARY KEY (session_id, id)
         );
         CREATE INDEX messages_order ON messages(session_id, ordinal);
         CREATE TABLE attachments (
           id TEXT PRIMARY KEY,
           name TEXT NOT NULL,
           mime_type TEXT NOT NULL,
           size INTEGER NOT NULL,
           is_image INTEGER NOT NULL,
           file_name TEXT NOT NULL
         );
         CREATE TABLE attachment_refs (
           session_id TEXT NOT NULL,
           file_id TEXT NOT NULL,
           PRIMARY KEY (session_id, file_id)
         );
         CREATE TABLE drafts (
           session_key TEXT PRIMARY KEY,
           text TEXT NOT NULL,
           attachments_json TEXT NOT NULL
         );
         INSERT INTO meta(key, value) VALUES ('schema_version', '1');",
    )
    .unwrap();
    conn
}
