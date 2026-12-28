# Features

- **Chat**
  - **Streaming responses**: Streams replies over the Anthropic-compatible Messages API with Think and Search toggles, tool steps, source cards, and link reading.
  - **Rich rendering**: Renders Markdown, syntax-highlighted code blocks, KaTeX math, tables, and Mermaid diagrams natively.
  - **Conversation controls**: Supports edit, regenerate, branch switching, stop, continue, and retry.
- **Sessions & Search**
  - **Organization**: Manages multiple conversations with generated titles, renaming, pinning, time-grouped history, and deletion.
  - **Full-text search**: Searches titles, messages, and thinking blocks locally with highlighted snippets, file chips, branch labels, pagination, and jump-to-message highlighting.
  - **Navigation**: Switches between a scroll list and a user-turn tree graph navigator.
- **Attachments & Voice**
  - **Files**: Adds attachments via picker, paste, or drag and drop with image preview, upload progress, and retry.
  - **Speech**: Supports voice input (16 kHz WAV ASR) and read-aloud (24 kHz PCM TTS).
- **Storage & Portability**
  - **Local database**: Persists sessions, message trees, drafts, settings, and API key in SQLite (WAL); attachment originals are stored alongside it.
  - **History archive**: Imports and exports ZIP v3 archives (`deepseek_data-<date>.zip`) with atomic replacement on import.
- **Cross-Platform**
  - **Appearance**: Supports light, dark, and system themes, English/Chinese localization, customizable UI/code fonts, and text scaling.
  - **Adaptive layout**: Shares components and theme tokens across desktop (Windows verified; Linux pending runtime validation) and Android 8+ (emulator verified; real-device checks pending).
