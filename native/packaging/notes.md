Loquara is now a new app: smaller, faster and written in Rust from the window to the speech recognition. Press a shortcut anywhere, speak, press it again, and the text lands where you were typing. Everything happens on your computer. No account, no ads, free.

## Install

| | |
|---|---|
| **Windows** 10 and 11 | `Loquara-Windows-x64-setup.exe`, or `Loquara-Windows-x64.exe` to run it without installing |
| **macOS**, Apple silicon | `Loquara-macOS-arm64.dmg` |
| **Arch Linux, Omarchy** | `Loquara-Arch-x64.pkg.tar.zst` |
| **Ubuntu 24.04** or newer, **Debian 13** | `Loquara-Linux-x64.deb` |
| Other Linux, with glibc 2.39 or newer | `Loquara-Linux-x64.tar.gz` |

The app is new and not signed by Microsoft or Apple, so the first start needs a confirmation:

- **Windows**: press *More info*, then *Run anyway*.
- **macOS**: drag Loquara to Applications and open it. Then go to *System Settings → Privacy & Security*, scroll down and press *Open Anyway*. Allow the microphone and Accessibility when Loquara asks; without the second it cannot insert text.

On Arch Linux and Omarchy:

```bash
curl -LO https://github.com/NikodemNowak/loquara/releases/latest/download/Loquara-Arch-x64.pkg.tar.zst
sudo pacman -U Loquara-Arch-x64.pkg.tar.zst
```

Then start Loquara, choose your languages (30–40 MB each) and press `Ctrl+Space` (`Alt+Space` on macOS).

## Wayland

In Hyprland, Omarchy included, the shortcut works at once. In Sway, bind a key to `loquara --toggle` and install `wtype`, which inserts the text; niri should work the same way but was not tested. Under Wayland GNOME and KDE let no app press keys in others. Bind a key to `loquara --toggle` in the system settings; if the text does not get into your program, it is in your notes, ready to copy. In an X11 session everything works.

## Good to know

- It does not update itself. New versions appear here; watch the releases to hear of them.
- The previous app, up to 0.13, is a separate program with its own larger models. You can remove it.
- `SHA256SUMS` lets you check the files.

Something does not work? [Open an issue](https://github.com/NikodemNowak/loquara/issues).
