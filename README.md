<p align="center"><img src="native/ui/icons/icon-256.png" width="112" alt=""></p>

<h1 align="center">Loquara</h1>

<p align="center">Speak anywhere, get text. Private dictation that runs entirely on your own device.</p>

<p align="center">
  <a href="https://loquara.app">loquara.app</a> ·
  <a href="https://github.com/NikodemNowak/loquara-mobile">iOS and Android source</a> ·
  <a href="LICENSE">Apache-2.0</a>
</p>

<p align="center"><img src="docs/loquara.jpg" alt="Loquara on a phone, a laptop and a monitor, joined by the light of a voice"></p>

Press a shortcut, say it, press again. The text lands where you were typing. Speech is recognized on your computer or phone and is never sent anywhere: no account, no ads, no analytics. The internet is used to download a language, 30–40 MB each, and once a day the computer app asks GitHub for the newest version number, which you can turn off. About 75 languages are available.

## Download

| | |
|---|---|
| **Windows** 10 and 11 | [Installer](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Windows-x64-setup.exe), or [one file](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Windows-x64.exe) to run without installing |
| **macOS**, Apple silicon | [Loquara-macOS-arm64.dmg](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-macOS-arm64.dmg) |
| **Arch Linux, Omarchy** | [Loquara-Arch-x64.pkg.tar.zst](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Arch-x64.pkg.tar.zst), see below |
| **Ubuntu 24.04** or newer, **Debian 13** | [Loquara-Linux-x64.deb](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Linux-x64.deb) |
| Other Linux, with glibc 2.39 or newer | [Loquara-Linux-x64.tar.gz](https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Linux-x64.tar.gz) |
| **Android** | [in testing on Google Play](#android-test) |
| **iPhone** | being finished in [loquara-mobile](https://github.com/NikodemNowak/loquara-mobile) |

Windows and macOS do not know the app yet and ask before its first start. On Windows press *More info*, then *Run anyway*. On macOS open it once, then press *Open Anyway* in *System Settings → Privacy & Security*, and allow the microphone and Accessibility when Loquara asks.

On Arch Linux and Omarchy:

```bash
curl -LO https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Arch-x64.pkg.tar.zst
sudo pacman -U Loquara-Arch-x64.pkg.tar.zst
```

### Wayland

In Hyprland, Omarchy included, the shortcut works at once. In Sway, bind a key to `loquara --toggle` and install `wtype`, which inserts the text; niri should work the same way but was not tested. Under Wayland GNOME and KDE let no app press keys in others. Bind a key to `loquara --toggle` in the system settings; if the text does not get into your program, it is in your notes, ready to copy. In an X11 session everything works.

## Android test

The Android app is open for testing on Google Play. Use the same Google account for both steps:

1. Join the [testers group](https://groups.google.com/g/loquara-testers).
2. [Become a tester](https://play.google.com/apps/testing/io.loquara.mobile) and install Loquara from Google Play.

Please stay in the test for 14 days: Google requires it before the app can be released to everyone. If something does not work, [open an issue](https://github.com/NikodemNowak/loquara-mobile/issues).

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
