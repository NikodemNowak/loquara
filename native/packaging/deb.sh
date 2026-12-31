#!/bin/bash
# Packs the release build for Debian and Ubuntu: packaging/deb.sh <version>
set -eu
cd "$(dirname "$0")/.."
root=$(mktemp -d)
chmod 755 "$root"
install -Dm755 target/release/loquara "$root/usr/bin/loquara"
install -Dm644 packaging/loquara.desktop "$root/usr/share/applications/loquara.desktop"
install -Dm644 ui/icons/icon-256.png "$root/usr/share/icons/hicolor/256x256/apps/loquara.png"
install -Dm644 ../LICENSE "$root/usr/share/doc/loquara/copyright"
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: loquara
Version: $1
Architecture: amd64
Maintainer: Loquara <NikodemNowak@users.noreply.github.com>
Homepage: https://github.com/NikodemNowak/loquara
Section: utils
Priority: optional
Depends: libc6 (>= 2.39), libasound2t64 | libasound2, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0
Recommends: pulseaudio-utils, dbus-bin
Description: Private dictation on your own computer
 Press a shortcut anywhere, speak, and the text lands where you type.
 Speech is recognized on the computer; nothing is sent anywhere.
CONTROL
dpkg-deb --root-owner-group --build "$root" Loquara-Linux-x64.deb
