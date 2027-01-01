#!/bin/bash
# Updates an installed rehearsal .app bundle from a local server on macOS:
# tests/update-macos.sh <rehearsal bin> <release bin> <version>
set -eu
old_bin=$1
new_bin=$2
version=$3
work=$(mktemp -d)
server_pid=""
cleanup() {
    pkill -f "$work/old/Loquara.app/Contents/MacOS/loquara" 2> /dev/null || true
    if [ -n "$server_pid" ]; then kill "$server_pid" 2> /dev/null || true; fi
    rm -rf "$work"
}
trap cleanup EXIT

make_app() {
    local dest=$1 bin=$2 ver=$3
    local contents="$dest/Contents"
    mkdir -p "$contents/MacOS" "$contents/Resources"
    cp "$bin" "$contents/MacOS/loquara"
    chmod 755 "$contents/MacOS/loquara"
    sed "s/VERSION/$ver/" packaging/Info.plist > "$contents/Info.plist"
    codesign --force --sign - "$dest"
    codesign --verify --strict "$dest"
}

mkdir -p "$work/old" "$work/new"
make_app "$work/old/Loquara.app" "$old_bin" "$version"
make_app "$work/new/Loquara.app" "$new_bin" "99.0.0"
hdiutil create -volname Loquara -srcfolder "$work/new" -format UDZO "$work/Loquara-macOS-arm64.dmg" > /dev/null

node tests/update-server.mjs "$work/Loquara-macOS-arm64.dmg" v99.0.0 Loquara-macOS-arm64.dmg > "$work/server.out" &
server_pid=$!
url=""
for _ in $(seq 50); do
    url=$(head -n 1 "$work/server.out" 2> /dev/null || true)
    case "$url" in http://127.0.0.1:*) break ;; esac
    sleep 0.1
done
[ -n "$url" ] || { echo "update server did not start"; exit 1; }

LOQUARA_UPDATE_URL="$url" LOQUARA_UPDATE_ACCEPT=1 "$work/old/Loquara.app/Contents/MacOS/loquara" --hidden 2> "$work/app.log" &

updated=0
for _ in $(seq 60); do
    cur=$(defaults read "$work/old/Loquara.app/Contents/Info.plist" CFBundleShortVersionString 2> /dev/null || true)
    if [ "$cur" = "99.0.0" ]; then
        updated=1
        break
    fi
    sleep 1
done
if [ "$updated" -ne 1 ]; then
    echo "app did not update to 99.0.0"
    cat "$work/app.log" || true
    exit 1
fi
sleep 2
if ! pgrep -f "$work/old/Loquara.app/Contents/MacOS/loquara" > /dev/null; then
    echo "updated app did not restart"
    cat "$work/app.log" || true
    exit 1
fi
echo "Updated successfully from $version to 99.0.0"
