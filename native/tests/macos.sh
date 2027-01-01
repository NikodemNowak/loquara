#!/bin/bash
# Dictates a recording into another program on macOS: tests/macos.sh <rehearsal build> <wav>
set -eu
export LOQUARA_SOUND=$2
loquara=$1
data="$HOME/Library/Application Support/io.loquara.native"
work=$(mktemp -d)
swiftc -o "$work/hands" tests/macos.swift
hands() { "$work/hands" "$@"; }

fail() {
    echo "FAILED: $*; overlay: $(hands overlay)"
    screencapture -x macos-failed.png
    exit 1
}
is_shown() { [ -n "$(hands overlay)" ] || fail "no overlay: $*"; }
is_gone() { [ -z "$(hands overlay)" ] || fail "still an overlay: $*"; }
is_at() { [ "$(hands overlay)" = "$1" ] || fail "not at $1"; }
has_notes() { [ "$(wc -l < "$data/notes.jsonl" | tr -d ' ')" = "$1" ] || fail "not $1 notes"; }
keeps_focus() { [ "$(cat "$work/text.state")" = key ] || fail "the other program lost the focus"; }
picture() { screencapture -x "macos-$1.png"; }
# To a point of the overlay.
point() {
    read -r x y _ <<< "$(hands overlay)"
    hands move $((x + $1 - 1)) $((y + $2))
    hands move $((x + $1)) $((y + $2))
    sleep 0.5
}
click() { hands click $((x + $1)) $((y + $2)); }

echo "may post events: $(hands may-post)"
mkdir -p "$data"
echo '{"languages":["en"]}' > "$data/settings.json" # Or the first start would come before.
"$loquara" --hidden 2> loquara.log &
app=$!
trap 'cat loquara.log' EXIT
for _ in $(seq 180); do
    [ "$(find "$data" -name 'model.tzf.verified' 2> /dev/null | wc -l)" -ge 1 ] && break
    sleep 1
done
sleep 3
hands pad "$work/text" &
sleep 3
keeps_focus
read -r left top right bottom <<< "$(hands area)"

echo "- dictate"
hands shortcut
sleep 9
picture overlay
hands escape
sleep 0.4
is_at "$(((left + right - 300) / 2)) $((bottom - 76)) 300 60"
keeps_focus
hands shortcut # Also while it asks.
sleep 4
picture inserted
is_gone "after the text"
has_notes 1
echo "inserted: $(cat "$work/text")"

echo "- a short one goes at once"
hands shortcut
sleep 2
is_shown "while listening"
hands escape
sleep 1.5
is_gone "after a short one"
has_notes 1

echo "- a long one can be restored"
hands shortcut
sleep 6
echo "  nobody presses again"
hands escape
picture asks
sleep 4
echo "  a key that bounces"
hands bounce
sleep 4
is_shown "after both"
echo "  twice"
hands escape-twice
sleep 1
picture discarded
point 196 30
click 196 30
sleep 4
is_gone "after it was restored"
has_notes 2
keeps_focus

echo "- the buttons, and nothing by a click on the body"
hands shortcut
sleep 1
point 150 10
picture hover
click 150 10
sleep 1.5
is_shown "after a click on the body"
keeps_focus
point 28 30
click 28 30
sleep 9 # It may have been a long one, as pictures take their time here.
is_gone "after 9 seconds"
hands shortcut
sleep 1
point 28 30
click 28 30
sleep 1.5
is_gone "after the button that discards"
has_notes 2

echo "- while the shortcut is held"
hands held
sleep 1
is_shown "to restore it"
sleep 8.5
is_gone "after the keys were let go"
has_notes 2
keeps_focus

echo "- drag"
hands shortcut
sleep 1
point 150 10
hands drag $((x + 150)) $((y + 10)) $((left + 162)) $((top + 22)) # Near the corner.
sleep 0.5
is_at "$((left + 16)) $((top + 16)) 300 60"
sleep 4
point 272 30
picture dragged
click 272 30
sleep 4
is_gone "after the button that finishes"
has_notes 3
keeps_focus
echo "inserted: $(cat "$work/text")"
[ "$(wc -w < "$work/text")" -gt 10 ] || fail "nothing was inserted"
kill $app
