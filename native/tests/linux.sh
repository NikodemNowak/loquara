#!/bin/bash
# Dictates a recording into another program under X11: tests/linux.sh <rehearsal build> <wav>
# With a second output, DUMMY1, it tries two screens as well.
set -eu
XDG_DATA_HOME=$(mktemp -d)
export XDG_DATA_HOME LOQUARA_SOUND=$2 LANG=pl_PL.UTF-8 WINIT_X11_SCALE_FACTOR=1
loquara=$1
notes=$XDG_DATA_HOME/io.loquara.native/notes.jsonl
settings=$XDG_DATA_HOME/io.loquara.native/settings.json

fail() {
    echo "FAILED: $*"
    import -window root linux-failed.png
    exit 1
}
overlay() { xdotool search --onlyvisible --name '^Loquara overlay$' 2>/dev/null; }
is_shown() { overlay > /dev/null || fail "no overlay: $*"; }
is_gone() { ! overlay > /dev/null || fail "still an overlay: $*"; }
geometry() {
    is_shown "to look at"
    eval "$(xdotool getwindowgeometry --shell "$(overlay)")" # X, Y, WIDTH, HEIGHT
}
is_at() {
    geometry
    [ "$X $Y $WIDTH $HEIGHT" = "$1" ] || fail "the overlay is at $X $Y $WIDTH $HEIGHT instead of $1"
}
has_notes() { [ "$(wc -l < "$notes")" = "$1" ] || fail "$(wc -l < "$notes") notes instead of $1"; }
picture() { import -window root "linux-$1.png"; }
# To a point of the overlay.
point() {
    geometry
    xdotool mousemove $((X + $1)) $((Y + $2))
    sleep 0.4
}
drag_to() {
    xdotool mousedown 1
    for step in 1 2 3 4 5 6 7 8; do
        xdotool mousemove $((X + 150 + ($1 - X - 150) * step / 8)) $((Y + 10 + ($2 - Y - 10) * step / 8))
        sleep 0.05
    done
    xdotool mouseup 1
    sleep 0.5
}
keeps_focus() {
    [ "$(xdotool getwindowfocus)" = "$field" ] || fail "the focus went to $(xdotool getwindowfocus getwindowname)"
}
# "Settings" is at this place from the left and from the bottom of the main window.
open_settings() {
    window=$(xdotool search --onlyvisible --name '^Loquara$' | tail -1)
    eval "$(xdotool getwindowgeometry --shell "$window")"
    xdotool mousemove --window "$window" "$1" $((HEIGHT - $2)) click 1
}
saved() {
    tr -d ' \n' < "$settings" | grep -q "$1" || fail "no $1 in $(cat "$settings")"
}
# In a longer dictation the first one only asks.
escape_twice() {
    xdotool key Escape
    sleep 0.4
    xdotool key Escape
}
begin() {
    "$loquara" --hidden &
    app=$!
}

end() {
    kill $app
    wait $app || true
}

mkdir -p "$(dirname "$settings")"
echo '{"languages":["pl","en"]}' > "$settings" # Or the first start would come before.
openbox &
begin
for _ in $(seq 120); do
    [ "$(find "$XDG_DATA_HOME" -name 'model.tzf.verified' | wc -l)" = 2 ] && break
    sleep 1
done
zenity --entry > inserted.txt &
sleep 3
xdotool mousemove 640 413 click 1 # Into the field.
sleep 1
field=$(xdotool getwindowfocus)
echo "focus: $(xdotool getwindowfocus getwindowname)"

echo "- dictate"
xdotool key ctrl+space
sleep 9
picture overlay
is_at "490 724 300 60"
keeps_focus
xdotool key Escape
sleep 0.5
picture asks
xdotool key ctrl+space # Also while it asks.
sleep 3
picture inserted
is_gone "after the text"
has_notes 1

echo "- a short one goes at once"
xdotool key ctrl+space
sleep 2
is_shown "while listening"
xdotool key Escape
sleep 1.5
is_gone "after a short one"
has_notes 1

echo "- a long one can be restored"
xdotool key ctrl+space
sleep 6
echo "  nobody presses again"
xdotool key Escape
sleep 4
echo "  a key that bounces"
xdotool key --delay 20 Escape Escape Escape
sleep 4
echo "  a key held down"
xdotool keydown Escape
sleep 2
xdotool keyup Escape
sleep 2
is_shown "after all of these"
picture asked
echo "  twice"
escape_twice
sleep 1
is_shown "to restore it"
picture discarded
point 196 30
xdotool click 1
sleep 3
is_gone "after it was restored"
has_notes 2
keeps_focus

echo "- but only for a moment"
xdotool key ctrl+space
sleep 6
escape_twice
sleep 7
is_shown "after 7 seconds"
sleep 2.5
is_gone "after 9 seconds"
has_notes 2

echo "- while the shortcut is held"
xdotool keydown ctrl keydown space
sleep 6
escape_twice
sleep 1
is_shown "to restore it"
picture held
xdotool keyup space keyup ctrl
sleep 9
is_gone "after the keys were let go"
has_notes 2
keeps_focus

echo "- the buttons, and nothing by a click on the body"
xdotool key ctrl+space
sleep 1
point 150 10
picture hover
xdotool click 1
sleep 1.5
is_shown "after a click on the body"
has_notes 2
point 28 30
picture hover-discard
xdotool click 1
sleep 1.5
is_gone "after the button that discards"
keeps_focus
xdotool key ctrl+space
sleep 1
point 150 10
echo "- drag"
drag_to 400 300
is_at "250 290 300 60"
point 150 10
drag_to 160 20 # Near the corner.
is_at "16 16 300 60"
picture dragged
sleep 4
point 272 30
picture hover-finish
xdotool click 1
sleep 3
is_gone "after the button that finishes"
has_notes 3
keeps_focus

echo "- another start knows the place, and the size"
end
sed -i 's/"overlay_is_small": false/"overlay_is_small": true/' "$settings"
begin
sleep 3
xdotool mousemove 640 600
xdotool key ctrl+space
sleep 3
is_at "16 16 148 40"
picture small
point 74 5
picture small-hover
xdotool mousemove 640 600
sleep 3
xdotool key Escape
sleep 0.4
picture small-asks
xdotool key Escape
sleep 1
picture small-discarded
xdotool key ctrl+space # A new one by accident.
sleep 1
is_at "16 16 148 40"
xdotool key Escape
sleep 1.5
is_shown "to restore the one before"
sleep 8
is_gone "after both"
has_notes 3

xdotool key Return
sleep 1
"$loquara" # Asks the running one to show itself.
sleep 2
picture notes
open_settings 60 48
sleep 2
picture settings
echo "- the light on the map of the screens"
on_map() { xdotool mousemove --window "$window" "$1" "$2"; sleep 0.1; }
on_map 360 397
xdotool mousedown 1
for step in 1 2 3 4 5; do on_map $((360 - step * 17)) $((397 - step * 20)); done
xdotool mouseup 1
sleep 1
picture settings-moved
saved '"overlay_place":{"x":0.0,"y":0.0}'
on_map 275 297
xdotool click --repeat 2 --delay 80 1
sleep 1
saved '"overlay_place":{"x":0.5,"y":1.0}'
cat inserted.txt
[ "$(grep -o "orekty" inserted.txt | wc -l)" = 3 ] || fail "not all three texts were inserted"
grep -q "najpierw do biura" inserted.txt # Without letters that the terminal may lack.
end

if [ -n "${3:-}" ]; then
    echo "- switch languages"
    LOQUARA_SOUND=$3 "$loquara" --hidden &
    app=$!
    zenity --entry > switch-inserted.txt &
    sleep 3
    xdotool mousemove 640 413 click 1
    sleep 1
    xdotool key ctrl+space
    sleep 27
    xdotool key ctrl+space
    sleep 6
    xdotool key Return
    sleep 1
    cat switch-inserted.txt
    [ "$(grep -o "najpierw do biura" switch-inserted.txt | wc -l)" = 2 ] || fail "expected two Polish sentences"
    [ "$(grep -o "satellite" switch-inserted.txt | wc -l)" = 1 ] || fail "expected one English sentence"
    grep -q "najpierw do biura.*satellite.*najpierw do biura" switch-inserted.txt || fail "sentences out of order"
    if tail -n 1 "$notes" | grep -q '\\n\\n'; then fail "empty line between switched languages"; fi
    end
fi

if [ -n "${4:-}" ]; then
    echo "- a language that nobody chose"
    echo '{"languages":["pl"]}' > "$settings"
    LOQUARA_SOUND=$4 "$loquara" --hidden &
    app=$!
    zenity --entry > foreign-inserted.txt &
    sleep 3
    xdotool mousemove 640 413 click 1
    sleep 1
    field=$(xdotool getwindowfocus)
    xdotool key ctrl+space
    sleep 8
    xdotool key ctrl+space
    sleep 3
    picture foreign-asks
    geometry
    [ "$WIDTH" -gt 320 ] || fail "it does not ask"
    point $((WIDTH - 50)) 30
    xdotool click 1
    sleep 1.5
    picture foreign-fetching
    for _ in $(seq 90); do
        tail -n 1 "$notes" | grep -q Amazonas && break
        sleep 1
    done
    tail -n 1 "$notes" | grep -q Amazonas || fail "the note was not corrected"
    saved '"languages":\["pl","de"\]'
    sleep 1
    picture foreign-done
    keeps_focus
    point $((WIDTH - 80)) 30
    xdotool click 1
    sleep 2
    is_gone "after the corrected text"
    xdotool key Return
    sleep 1
    cat foreign-inserted.txt
    grep -q Amazonas foreign-inserted.txt || fail "the corrected text was not inserted"
    end
fi

xrandr | grep -q DUMMY1 || exit 0
echo "- two screens, twice the pixels"
xrandr --addmode DUMMY1 1280x800
xrandr --output DUMMY1 --mode 1280x800 --right-of DUMMY0
export WINIT_X11_SCALE_FACTOR=2
echo '{"shortcut":"Ctrl+Space","languages":["pl"],"microphone":null}' > "$settings"
begin
sleep 3
zenity --entry > /dev/null &
sleep 2
other=$(xdotool getactivewindow)
xdotool windowmove "$other" 1700 300
sleep 1
xdotool key ctrl+space
sleep 3
is_at "1620 648 600 120"
picture second-screen
echo "- to the other one"
point 300 20
xdotool mousedown 1
for x in 1800 1600 1400 1290 1270 1100 900 640; do xdotool mousemove $x 90; sleep 0.05; done
xdotool mouseup 1
sleep 0.5
is_at "340 32 600 120"
picture first-screen
sleep 1.5
escape_twice
sleep 1.5
xdotool key ctrl+space
sleep 2
is_at "1620 32 600 120"
echo "- unplugged"
xrandr --output DUMMY1 --off
sleep 2.5
is_at "340 32 600 120"
sleep 1
escape_twice
sleep 1
xrandr --output DUMMY1 --mode 1280x800 --right-of DUMMY0
sleep 1
"$loquara"
sleep 2
open_settings 120 96
sleep 2
saved '"overlay_screen":null'
xdotool key Tab space Down
sleep 1
saved '"overlay_screen":"DUMMY0"'
saved '"overlay_place":{"x":0.5,"y":0.5}'
xdotool mousemove --window "$window" 700 300 click --repeat 2 5
sleep 1
picture settings-screens
end
