<p align="center"><img src="native/ui/icons/icon-256.png" width="112" alt=""></p>

<h1 align="center">Loquara</h1>

<p align="center">Speak anywhere, get text. Private dictation that runs entirely on your own device.</p>

<p align="center">
  <a href="https://github.com/NikodemNowak/loquara/releases/latest">Download</a> ·
  <a href="https://github.com/NikodemNowak/loquara-mobile">iOS and Android source</a> ·
  <a href="LICENSE">Apache-2.0</a>
</p>

Press a shortcut, say it, press again. The text lands where you were typing. Speech is recognized on your computer or phone and is never sent anywhere: no account, no ads, no analytics. The internet is used only to download a language, 30–40 MB each. About 75 are available.

## Download

| System | File |
| --- | --- |
| Windows 10 and 11 | [Installer](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Windows-x64-setup.exe) or [a single program](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Windows-x64.exe) that needs no installation |
| macOS 12 or newer, Apple silicon | [Disk image](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-macOS-arm64.dmg) |
| Linux, x64 | [Package for Ubuntu 24.04 or newer](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Linux-x64.deb) or [an archive](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Linux-x64.tar.gz) |
| Android | [APK](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Android.apk) |
| iOS | [Unsigned IPA](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-iOS-unsigned.ipa) to sideload |

**Windows** may warn about an unknown publisher, because the program is not signed: choose *More info*, then *Run anyway*.

**macOS** builds are not notarized. If macOS refuses to open Loquara, allow it in *System Settings → Privacy & Security*, or run `xattr -dr com.apple.quarantine /Applications/Loquara.app`. Allow the microphone, and *Accessibility* so that Loquara can paste into other apps.

**Linux** needs X11, or an app running through XWayland. Elsewhere the text waits in the clipboard.

## Use

- `Ctrl+Space` starts and ends dictation (`Alt+Space` on macOS). Or hold the keys while you speak. `Esc` discards. A dictation longer than five seconds needs a second `Esc`, and can still be restored for a moment.
- Words appear in a small overlay while you speak. Drag it wherever you like, or let the settings show only the light of your voice. The text is inserted once, when you finish, and your clipboard is given back.
- Music in other apps sounds as if it came from the next room while you dictate. In the settings you can have it lowered, paused or left alone instead. Calls are never touched. On Linux this needs `pactl`, from `pulseaudio-utils`.
- Speak any of the languages you chose; Loquara tells them apart.
- Every dictation stays in your notes until you delete it.

## Light

Measured on Windows: one 15 MB file, about 4 MB of private memory when idle in the tray, 85–96 MB with two languages loaded, about 9% of one processor core while listening, and the text about 0.15 s after you finish.

There is no browser inside. The interface is [Slint](https://slint.dev), the rest is Rust, and speech is recognized by [TinyASR](https://github.com/dkaraush/tinyasr), an open-source engine and models by Telegram.

## Build

```bash
cd native
cargo run --release
```

Rust 1.95 or newer. On Linux also `libasound2-dev libxkbcommon-dev libxkbcommon-x11-0 libfontconfig1-dev`.

`native/check.sh` runs the checks of a pull request.

The recognition core is shared with the phones and lives in [loquara-mobile](https://github.com/NikodemNowak/loquara-mobile).

`src` and `src-tauri` hold the previous app, up to 0.14, which used larger models and is no longer developed. Its last release is [0.13.0](https://github.com/NikodemNowak/loquara/releases/tag/v0.13.0).

## License

[Apache License 2.0](LICENSE). The Loquara name and logo are not covered by it. The speech models are Apache-2.0 and downloaded by the app. The typeface is [Onest](https://github.com/simpals/onest), under the SIL Open Font License.
