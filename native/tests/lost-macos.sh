#!/bin/bash
# What becomes of the words and the clipboard on macOS when something goes wrong:
# tests/lost-macos.sh <rehearsal build> <wav>. Goes through all of it, whatever fails on the way.
set -u
export LOQUARA_SOUND=$2
loquara=$1
data="$HOME/Library/Application Support/io.loquara.native"
notes=$data/notes.jsonl
work=$(mktemp -d)
swiftc -o "$work/hands" tests/macos.swift
hands() { "$work/hands" "$@"; }
bad=0

check() { # what, then a command
    local what=$1
    shift
    if "$@"; then echo "ok   $what"; else echo "LOST $what"; bad=$((bad + 1)); fi
}
is_shown() { [ -n "$(hands overlay)" ]; }
is_hidden() { [ -z "$(hands overlay)" ]; }
picture() { screencapture -x "macos-lost-$1.png"; }
count() { if [ -e "$notes" ]; then wc -l < "$notes" | tr -d ' '; else echo 0; fi; }
has_notes() { [ "$(count)" = "$1" ] || { echo "     $(count) notes instead of $1"; false; }; }
long() { [ "$(wc -c < "$1")" -gt 20 ] || { echo "     only: $(cat "$1")"; false; }; }
begin() { "$loquara" --hidden 2>> "$work/log" & app=$!; sleep 4; }
end() { kill -9 $app; wait $app 2> /dev/null; }
dictate() { hands shortcut; sleep 5; hands shortcut; sleep 4; }
field() { # What kind of window to dictate into; its text is always in the file.
    : > "$work/text"
    "$work/hands" pad "$work/text" "$1" &
    pad=$!
    sleep 3
}
close() { kill -9 $pad; wait $pad 2> /dev/null; }
is_ours() { pbpaste > "$work/clipboard"; long "$work/clipboard" && ! grep -q "copied before" "$work/clipboard"; }
is_theirs() { [ "$(pbpaste)" = "copied before" ] || { echo "     instead: $(pbpaste | head -c 200)"; false; }; }

begin
for _ in $(seq 180); do
    [ "$(find "$data" -name 'model.tzf.verified' 2> /dev/null | wc -l)" -ge 1 ] && break
    sleep 1
done
sleep 3

echo "- the clipboard with every kind of content"
field text
hands copy-everything
hands clipboard > "$work/before"
cat "$work/before"
dictate
hands clipboard > "$work/after"
check "all of it comes back" diff "$work/before" "$work/after"
check "the text arrives" long "$work/text"
close

echo "- a program that is slow to paste"
printf 'copied before' | pbcopy
field slow
dictate
check "the new text arrives" long "$work/text"
check "the clipboard comes back" is_theirs
close

echo "- nowhere to write"
for kind in list button; do
    printf 'copied before' | pbcopy
    field $kind
    echo "  the focus is on: $(hands focus)"
    dictate
    check "a $kind leaves the text in the clipboard" is_ours
    check "a $kind says so" is_shown
    picture nowhere
    sleep 4
    close
done

echo "- a password"
printf 'copied before' | pbcopy
before=$(count)
field password
hands shortcut
sleep 3
hands shortcut
sleep 3
picture password
check "nothing is written into it" [ ! -s "$work/text" ]
check "no note" has_notes "$before"
check "nothing in the clipboard" is_theirs
close
sleep 4

echo "- a silent microphone"
field text
hands shortcut
sleep 3
picture listening
hands shortcut
sleep 4
end
(head -c 44 "$2"; head -c 960000 /dev/zero) > "$work/silence.wav"
LOQUARA_SOUND=$work/silence.wav begin
hands shortcut
sleep 3
picture silent
hands shortcut
sleep 6
end

echo "- the program ends in the middle"
begin
before=$(count)
hands shortcut
sleep 7
end
begin
check "the words are a note after a crash" has_notes $((before + 1))
tail -1 "$notes"
before=$(count)
hands shortcut
sleep 6
hands tray q
sleep 1
picture tray
sleep 4
check "it quits from its menu" [ -z "$(ps -p $app -o pid=)" ]
check "the words are a note after that" has_notes $((before + 1))
kill -9 $app 2> /dev/null

echo "- the recognition fails in the middle"
# Before the recording is over. The old bash of macOS does not pass it on otherwise.
export LOQUARA_FAIL=5
begin
unset LOQUARA_FAIL
before=$(count)
hands shortcut
sleep 11
picture failed
check "the words so far are a note" has_notes $((before + 1))
check "no window opens" [ "$(hands window)" = 0 ]
end

echo "- the note cannot be saved"
begin
printf 'copied before' | pbcopy
chmod 400 "$notes"
dictate
picture not-saved
chmod 600 "$notes"
check "the text stays in the clipboard" is_ours
check "it says so" is_shown
sleep 5

echo "- paste the last one from the menu"
close
field text
printf 'copied before' | pbcopy
hands tray p
sleep 3
check "it arrives" long "$work/text"
check "the clipboard comes back" is_theirs

echo "- begun in the window of Loquara"
"$loquara"
sleep 2
hands shortcut
sleep 1.5
check "its own window is enough" is_hidden
close
field text
check "the overlay shows that it listens" is_shown
picture left
hands shortcut
sleep 3
end
close
cat "$work/log"
[ $bad = 0 ] || { echo "$bad of these went wrong"; exit 1; }
