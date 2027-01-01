#!/bin/bash
# What becomes of the words and the clipboard under X11 when something goes wrong:
# tests/lost.sh <rehearsal build> <wav>. Goes through all of it, whatever fails on the way.
set -u
XDG_DATA_HOME=$(mktemp -d)
export LOQUARA_SOUND=$2 LANG=en_US.UTF-8 XDG_DATA_HOME WINIT_X11_SCALE_FACTOR=1
loquara=$1
work=$(mktemp -d)
notes=$XDG_DATA_HOME/io.loquara.native/notes.jsonl
bad=0

check() { # what, then a command
    local what=$1
    shift
    if "$@"; then echo "ok   $what"; else echo "LOST $what"; bad=$((bad + 1)); fi
}
overlay() { xdotool search --onlyvisible --name '^Loquara overlay$' 2> /dev/null; }
is_shown() { overlay > /dev/null; }
is_hidden() { ! overlay > /dev/null; }
picture() { import -window root "linux-lost-$1.png"; }
clipboard() { timeout 3 xclip -o -selection clipboard "$@" 2> /dev/null; }
has() { clipboard "${@:3}" | grep -q "$1" || { echo "     $2: $(clipboard | head -c 200)"; false; }; }
same() { clipboard "${@:2}" | cmp - "$1"; }
count() { if [ -e "$notes" ]; then wc -l < "$notes"; else echo 0; fi; }
has_notes() { [ "$(count)" = "$1" ] || { echo "     $(count) notes instead of $1"; false; }; }
long() { [ "$(wc -c < "$1")" -gt 20 ] || { echo "     only: $(cat "$1")"; false; }; }
copy() { xclip -selection clipboard "$@"; }
begin() { "$loquara" --hidden 2>> "$work/log" & app=$!; sleep 3; }
end() { kill -9 $app; wait $app 2> /dev/null; }
shortcut() { xdotool key ctrl+space; }
dictate() { shortcut; sleep 4; shortcut; sleep 3; }
escape_twice() { xdotool key Escape; sleep 0.4; xdotool key Escape; }
# shellcheck disable=SC2120
field() { # A window to write into; its text ends up in a file.
    zenity --entry "$@" > "$work/inserted" &
    zenity=$!
    sleep 2
    xdotool mousemove 640 413 click 1
    sleep 0.5
}
enter() { xdotool key Return; wait $zenity; }

mkdir -p "$XDG_DATA_HOME/io.loquara.native"
# Or the first start would come before.
echo '{"languages":["en"]}' > "$XDG_DATA_HOME/io.loquara.native/settings.json"
openbox &
begin
for _ in $(seq 120); do
    [ "$(find "$XDG_DATA_HOME" -name 'model.tzf.verified' | wc -l)" -ge 1 ] && break
    sleep 1
done
sleep 3

echo "- the clipboard with every kind of content"
convert -size 1600x1200 plasma:red-blue "$work/large.png"
ls -l "$work/large.png"
echo '<b>copied</b> before' > "$work/copied.html"
printf 'file:///etc/hosts\r\nfile:///etc/passwd\r\n' > "$work/files"
printf 'copy\nfile:///etc/hosts' > "$work/gnome"
field
for kind in image/png:large.png text/html:copied.html text/uri-list:files x-special/gnome-copied-files:gnome; do
    copy -t "${kind%%:*}" -i "$work/${kind#*:}"
    dictate
    check "${kind%%:*}" same "$work/${kind#*:}" -t "${kind%%:*}"
done
echo "copied before" | copy
dictate
check "text" has "copied before" "instead"
enter
check "the texts arrive" long "$work/inserted"

echo "- a program that is slow to paste"
field
shortcut
sleep 4
kill -STOP $zenity
shortcut
sleep 1
kill -CONT $zenity
sleep 2
enter
check "the new text arrives" long "$work/inserted"
check "the clipboard comes back" has "copied before" "instead"

echo "- a terminal"
xfce4-terminal --disable-server -x bash -c "cat > $work/typed" &
sleep 4
dictate
xdotool key Return
sleep 0.5
xdotool key ctrl+d
sleep 1
check "the text arrives" long "$work/typed"

echo "- nowhere to write"
echo "copied before" | copy
field
xprop -id "$(xdotool getactivewindow)" -f _NET_WM_WINDOW_TYPE 32a -set _NET_WM_WINDOW_TYPE _NET_WM_WINDOW_TYPE_DESKTOP
dictate
clipboard > "$work/clipboard"
check "the desktop leaves the text in the clipboard" [ "$(wc -c < "$work/clipboard")" -gt 20 ]
check "it says so" is_shown
picture nowhere
kill $zenity
sleep 4

echo "- a silent microphone"
field
shortcut
sleep 4
picture listening
xdotool key Escape
end
(head -c 44 "$2"; head -c 960000 /dev/zero) > "$work/silence.wav"
LOQUARA_SOUND=$work/silence.wav begin
shortcut
sleep 3
picture silent
shortcut
sleep 6
end

echo "- the program ends in the middle"
begin
before=$(count)
shortcut
sleep 7
end
begin
check "the words are a note after a crash" has_notes $((before + 1))
tail -1 "$notes"
end
begin
check "but only once" has_notes $((before + 1))
shortcut
sleep 7
kill $app
wait $app 2> /dev/null
begin
check "the words are a note after the computer was turned off" has_notes $((before + 2))
end

echo "- the recognition fails in the middle"
LOQUARA_FAIL=5 begin
before=$(count)
shortcut
sleep 7
picture failed
check "the words so far are a note" has_notes $((before + 1))
check "no window opens" [ -z "$(xdotool search --onlyvisible --name '^Loquara$')" ]
end

echo "- the disk is full"
echo "copied before" | copy
begin
mv "$notes" "$work/notes"
ln -s /dev/full "$notes"
dictate
picture not-saved
clipboard > "$work/clipboard"
check "the text stays in the clipboard" [ "$(wc -c < "$work/clipboard")" -gt 20 ]
check "it says so" is_shown
rm "$notes"
mv "$work/notes" "$notes"
sleep 4

echo "- an accidental start after a discarded one"
before=$(count)
shortcut
sleep 7
escape_twice
sleep 1
shortcut
sleep 1.5
xdotool key Escape
sleep 1
picture restore
check "it can still be restored" is_shown
if is_shown; then
    eval "$(xdotool getwindowgeometry --shell "$(overlay)")"
    xdotool mousemove $((X + WIDTH - 90)) $((Y + 30)) click 1
    sleep 3
fi
check "and is" has_notes $((before + 1))
sleep 6

echo "- begun in the window of Loquara"
"$loquara"
for _ in $(seq 50); do
    [ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = Loquara ] && break
    sleep 0.2
done
sleep 1
shortcut
sleep 1.5
check "its own window is enough" is_hidden
xdotool windowactivate "$(xdotool search --onlyvisible --class zenity | tail -1)"
sleep 1.5
check "the overlay shows that it listens" is_shown
picture left
shortcut
sleep 3
end
cat "$work/log"
[ $bad = 0 ] || { echo "$bad of these went wrong"; exit 1; }
