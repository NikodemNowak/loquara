Loquara now follows you when you change the language in the middle of a dictation, offers a language you forgot to add, and can update itself.

## New

- **Switch languages while you speak.** Choose more than one language in the settings and just talk. A new sentence in another language is noticed on its own. Single foreign words inside a sentence still come out in the language around them.
- **A language you did not add?** When Loquara hears one, it asks whether to add it, downloads it only if you agree and then reads the same words again. Until then the sound stays in memory and is never saved.
- **Updates.** Once a day Loquara asks GitHub for the newest version number. Nothing about you is sent, and nothing is downloaded until you press *Update*. On Linux the button opens this page. You can turn the check off in the settings. Version 0.15 does not have this yet, so download this one yourself. Loquara installs only updates signed with its own key.
- **Older processors** without AVX recognize speech about twice as fast.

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

- The previous app, up to 0.13, is a separate program with its own larger models. You can remove it.
- After an update macOS may ask for Accessibility again, as the app is not signed by Apple.
- `SHA256SUMS` lets you check the files.

Something does not work? [Open an issue](https://github.com/NikodemNowak/loquara/issues).
