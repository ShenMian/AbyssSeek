# Data storage

App data lives in NSH's per-app directory (override with `ABYSSSEEK_DATA_DIR`):

```text
%APPDATA%\ai.abyssseek.native\
  chat.sqlite3      sessions, messages, drafts, settings, API key
  chat.sqlite3-wal
  files\            attachment originals
```

The API key is stored in plain text in SQLite without OS credential storage or database encryption.
