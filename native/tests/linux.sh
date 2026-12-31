#!/bin/bash
# Dictates a recording into another program under X11: tests/linux.sh <rehearsal build> <wav>
set -eu
export LOQUARA_SOUND=$2 LANG=pl_PL.UTF-8 XDG_DATA_HOME=$(mktemp -d)
openbox &
"$1" --hidden &
app=$!
for _ in $(seq 120); do
    [ "$(find "$XDG_DATA_HOME" -name 'model.tzf.verified' | wc -l)" = 2 ] && break
    sleep 1
done
zenity --entry > inserted.txt &
sleep 3
xdotool mousemove 640 413 click 1 # Into the field.
sleep 1
echo "focus: $(xdotool getwindowfocus getwindowname)"
xdotool key ctrl+space
sleep 9
import -window root linux-overlay.png
echo "focus: $(xdotool getwindowfocus getwindowname), active: $(xdotool getactivewindow getwindowname)"
xdotool key ctrl+space
sleep 3
import -window root linux-inserted.png
xdotool key Return
sleep 1
"$1" # Asks the running one to show itself.
sleep 2
import -window root linux-notes.png
kill $app
cat inserted.txt
grep -q "najpierw do biura" inserted.txt # Without letters that the terminal may lack.
