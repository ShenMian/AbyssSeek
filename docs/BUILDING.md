# Building from source

## Requirements

- Rust 1.97+ (edition 2024)
- [Native Shell] CLI 0.11+
- Windows 10/11 x64, Linux (GTK 4.14+, glibc 2.39+), macOS 14+, or Android 8 (API 26)+
- Working microphone and audio output device for voice features

## Build & Run

```sh
nsh check # compile the app crates
nsh test  # run unit and headless UI tests
nsh run   # launch the desktop app
nsh package --target windows --icon icon.png
```

On Linux (Ubuntu 24.04+, install `clang libclang-dev libgtk-4-dev libwebkitgtk-6.0-dev libasound2-dev pkg-config` first):

```sh
nsh package --target linux --icon icon.png
```

On macOS:

```sh
nsh package --target macos --arch universal --sign - --icon icon.png
```

For Android (requires `nsh component add android` and a connected device or emulator):

```sh
nsh run --target android
nsh package --target android --icon icon.png
```

On first launch, open Settings from the sidebar (or press Send without a key) to set the API origin (default `https://api.deepseek.com`), then paste and verify your API key.

[Native Shell]: https://nsh.dev
