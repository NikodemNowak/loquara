# Loquara

**Private, on-device dictation for Windows, macOS and Linux.**

Press a shortcut anywhere, speak naturally, and the words land at your caret.

[Website](https://loquara.nikodemnowak.pl) · [Releases](https://github.com/NikodemNowak/loquara/releases) · [Issues](https://github.com/NikodemNowak/loquara/issues) · [License](LICENSE)

[![CI](https://github.com/NikodemNowak/loquara/actions/workflows/build.yml/badge.svg)](https://github.com/NikodemNowak/loquara/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/NikodemNowak/loquara?style=flat-square&label=release)](https://github.com/NikodemNowak/loquara/releases)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-black?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-black?style=flat-square)](#system-requirements)

![Loquara interface](docs/screenshots/loquara-interface.png)

*Loquara 0.13.0: one shortcut, a live draft, and a floating recorder. Interface preview; the transcript is sample content.*

## Overview

Loquara is a native desktop dictation app built for people who write all day. It records from the system microphone, transcribes locally with **Cohere Transcribe 2**, and pastes the result into the focused application.

Everything runs locally: no account, no API key, and no audio leaving the machine. The speech model is downloaded once inside the app, and the same shortcut works in editors, browsers, terminals, chat apps, and anything else that accepts text.

## Download

The current release is **v0.13.0** (17 December 2026). See [all releases](https://github.com/NikodemNowak/loquara/releases) for older versions and release notes.

| Platform | File | Size | Notes |
| --- | --- | ---: | --- |
| Windows 10/11, x64 | [Installer `.exe`](https://github.com/NikodemNowak/loquara/releases/download/v0.13.0/Loquara_0.13.0_x64-setup.exe) | 11.1 MB | Per-user install; no administrator rights |
| Windows 10/11, x64 | [MSI package](https://github.com/NikodemNowak/loquara/releases/download/v0.13.0/Loquara_0.13.0_x64_en-US.msi) | 24.8 MB | Alternative MSI installer |
| macOS, Apple silicon | [Disk image `.dmg`](https://github.com/NikodemNowak/loquara/releases/download/v0.13.0/Loquara_0.13.0_aarch64.dmg) | 9.0 MB | Apple silicon (M1+); Intel Macs use v0.10.0 |
| Linux, X11/XWayland | [Debian package `.deb`](https://github.com/NikodemNowak/loquara/releases/download/v0.13.0/Loquara_0.13.0_amd64.deb) | 10.2 MB | Debian/Ubuntu |
| Linux, X11/XWayland | [AppImage](https://github.com/NikodemNowak/loquara/releases/download/v0.13.0/Loquara_0.13.0_amd64.AppImage) | 81.8 MB | Portable alternative |

The speech model is downloaded by the app on first launch: Cohere Transcribe 2 (2.35 GB) on computers with a dedicated graphics card, Cohere Transcribe 2 Nano (528 MB) everywhere else. Both are available in Settings → Models.

## Install

### Windows

1. Download and run `Loquara_0.13.0_x64-setup.exe` (or the MSI).
2. Launch Loquara and download the local speech model when prompted.
3. Press `Ctrl+Space` anywhere to start or stop dictation.

The installer is per-user and does not require administrator rights.

### macOS

1. Download `Loquara_0.13.0_aarch64.dmg`, open it, and drag Loquara to **Applications**.
2. The build is ad-hoc signed, not notarized by Apple. On first launch, **right-click → Open**, or clear the quarantine flag:

   ```bash
   xattr -dr com.apple.quarantine /Applications/Loquara.app
   ```

3. Allow **Microphone** access when prompted.
4. Enable Loquara in **System Settings → Privacy & Security → Accessibility** so it can paste into the focused app. If the keystroke is refused, the transcript remains in the clipboard.
5. Press `Ctrl+Shift+Space` (macOS reserves `Ctrl+Space` for input switching) or your configured shortcut.

### Linux

1. Install the `.deb`, or make the AppImage executable:

   ```bash
   chmod +x Loquara_0.13.0_amd64.AppImage
   ./Loquara_0.13.0_amd64.AppImage
   ```

2. Install `xdotool` for automatic paste:

   ```bash
   sudo apt install xdotool        # Debian / Ubuntu
   sudo dnf install xdotool        # Fedora
   sudo pacman -S xdotool          # Arch
   ```

3. Global shortcuts and automatic paste use **X11**. On Wayland, run Loquara through **XWayland**; a pure Wayland session does not expose global shortcut registration or `xdotool` window access.
4. Download the local model on first launch and press the shortcut to dictate.

## Features

- **System-wide shortcut.** `Ctrl+Space` on Windows and Linux; `Ctrl+Shift+Space` on macOS. Fully configurable, with toggle or push-to-talk mode.
- **Local-only.** Cohere Transcribe 2 runs on the dedicated graphics card through Vulkan (NVIDIA, AMD, Intel) when there is one, and on the processor otherwise, with CPU kernels picked for the processor at run time. The app suggests the model that suits the machine.
- **Live draft.** Progressive local decoding builds a transcript in the app and clipboard while you speak. The destination stays untouched until you stop, then the complete result is pasted once.
- **Media muffling.** Automatically muffles background audio while you dictate (like hearing music through a wall), or ducks/pauses playback, and restores it smoothly when you stop.
- **Voice commands, fillers & snippets.** Strip filler words automatically, trigger spoken commands (new line, undo, press Enter), expand custom snippets, and configure per-app profiles.
- **Terminal-aware paste.** Uses `Ctrl+V` in standard apps and `Ctrl+Shift+V` in Windows Terminal, WSL, Git Bash, Termius, Alacritty, WezTerm, Ghostty, PuTTY, and Linux terminals when the focused window can be identified.
- **Floating recorder.** A compact, noise-adaptive overlay with clear start, stop, and transcript-ready states.
- **14 languages.** The interface itself is available in Polish and English and follows the system language, with a manual override.
- **Vocabulary.** Add the names and terms you use; Loquara fixes similar-sounding misrecognitions of them on its own ("kloda" becomes "Claude").
- **History and retention.** Review past recordings and transcripts, and delete audio automatically after 1, 7, or 30 days.
- **Tray integration.** Start dictation, paste the last transcript, or launch minimized to the tray.

## Privacy

Loquara does not send audio or transcripts anywhere. The local engine, history, vocabulary, and settings stay on the machine.

Local data lives in:

- **Windows:** `%APPDATA%\io.loquara.desktop\`
- **macOS:** `~/Library/Application Support/io.loquara.desktop/`
- **Linux:** `~/.local/share/io.loquara.desktop/`

Models are stored in the `models/` subdirectory. The only network traffic is the one-time model download.

## System requirements

| | Minimum |
| --- | --- |
| Windows | Windows 10 or 11, x64 |
| macOS | Apple silicon (M1 or newer). Intel Macs: use v0.10.0, the last universal build |
| Linux | X11 or XWayland; Debian/Ubuntu package or AppImage; `xdotool` for automatic paste |
| Memory | 2 GB RAM |
| Disk | 700 MB for the local model |
| Network | Required once to download the model |

## Architecture

Loquara is a Tauri 2 desktop application:

- **Frontend:** React 19, TypeScript, Vite, Fluent UI icons, Radix UI.
- **Desktop shell:** Rust, `cpal` for audio capture, `rusqlite` for local storage. Windows uses Win32 window management and `SendInput`; macOS uses System Events for paste; Linux uses `xdotool` on X11.
- **Speech engine:** [`transcribe.cpp`](https://github.com/handy-computer/transcribe.cpp) (ggml) through its `transcribe-cpp` Rust bindings, running GGUF models; on Windows as a shared library with loadable CPU and Vulkan backend modules. Building on Windows needs the [Vulkan SDK](https://vulkan.lunarg.com/sdk/home#windows) (`VULKAN_SDK` set).

## Development

### Prerequisites

- **Bun 1.5+**
- **Rust** stable with edition 2024
- **Windows:** Visual Studio C++ build tools and CMake
- **macOS:** Xcode command line tools
- **Linux:** `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `libasound2-dev`, `libxdo-dev`, `libx11-dev`, `libdbus-1-dev`, `libssl-dev`, and `cmake`

### Run the app

```bash
bun install
bun run tauri dev
```

### Test

```bash
# Frontend
bun run test

# Rust unit and platform tests
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

### Preview the interface

```bash
bun run preview                      # every window state in a browser, without Rust
bun run screenshots before           # photographs all states into screenshots/before
bun run screenshots after recording  # only the states whose name contains "recording"
```

The states and their sample data live in [`preview/`](preview/) and are not part of the installed app. `screenshots/index.html` shows all sets side by side. Screenshots need Google Chrome or Microsoft Edge.

### Check the code

```bash
bun run check
bun run lint
bun run fmt
```

### Build installers

```bash
bun run tauri build
```

Bundles land in `src-tauri/target/release/bundle/`. The GitHub **release** workflow builds Windows, macOS (Apple silicon), and Linux on matching runners and uploads the artifacts.

## Release

The release workflow builds and tests the app on Windows, macOS, and Linux, then publishes a draft GitHub release. Publishing a tag such as `v0.10.0` produces the five assets listed under [Download](#download).

Before publishing:

```bash
bun run test
cargo test --manifest-path src-tauri/Cargo.toml --lib
bun run build
```

The current CI and release workflows live in [`.github/workflows`](.github/workflows).

## Website

The landing page is a static site in [`site/`](site/), with:

- Polish and English copy selected from the browser language
- Light and dark themes selected from the system
- A live interface preview matching the current app shell
- Direct downloads for every platform and installer format

```bash
bun run site:dev       # http://localhost:1421
bun run site:build     # static output in site/dist
bun run site:preview   # production build at http://127.0.0.1:4173
```

The production URL is [loquara.nikodemnowak.pl](https://loquara.nikodemnowak.pl). Deployment and pre-release checks are documented in [`site/README.md`](site/README.md). The app CI does not publish the site.

## License

[Apache License 2.0](LICENSE). Versions up to 0.14.1 were released under the MIT License.

### Third-party models and libraries

The speech models are [Cohere Transcribe 2](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) and [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano), © Cohere, licensed under [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0). Loquara downloads their 8-bit (Q8_0) GGUF conversions published by the transcribe.cpp project ([2B](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf), [Nano](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf)), pinned to a revision and checked against their SHA-256. The inference library [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and the [ggml](https://github.com/ggml-org/ggml) runtime it bundles are MIT-licensed.
