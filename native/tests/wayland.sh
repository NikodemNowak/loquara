#!/bin/bash
# Dictates a recording into other programs under Wayland: tests/wayland.sh <hyprland|sway> <rehearsal build> <wav>
# Hyprland needs a graphics card with a screen, which vkms can play, and a seat, given by seatd.
set -eu
compositor=$1
loquara=$(realpath "$2")
LOQUARA_SOUND=$(realpath "$3")
XDG_DATA_HOME=$(mktemp -d)
XDG_RUNTIME_DIR=$(mktemp -d)
chmod 700 "$XDG_RUNTIME_DIR"
export XDG_DATA_HOME XDG_RUNTIME_DIR LOQUARA_SOUND LANG=pl_PL.UTF-8 LC_ALL=C.UTF-8 XDG_SESSION_TYPE=wayland
notes=$XDG_DATA_HOME/io.loquara.native/notes.jsonl
settings=$XDG_DATA_HOME/io.loquara.native/settings.json
log=$PWD/$compositor.log

picture() { grim "$compositor-$1.png" || true; }
fail() {
    echo "FAILED: $*"
    picture failed
    windows || true
    tail -40 "$log" || true
    exit 1
}
windows() {
    if [ "$compositor" = hyprland ]; then
        hyprctl clients -j | jq -c '.[] | {class, title, at, size, xwayland, focusHistoryID}'
    else
        swaymsg -t get_tree | jq -c '.. | objects | select(.pid) | {app_id, name, rect, focused}'
    fi
}
in_front() {
    if [ "$compositor" = hyprland ]; then
        hyprctl activewindow -j | jq -r .class
    else
        swaymsg -t get_tree | jq -r '.. | objects | select(.pid and .focused) | .app_id // .window_properties.class'
    fi
}
keeps_focus() { [ "$(in_front)" = "$1" ] || fail "the focus went from $1 to $(in_front)"; }
has_notes() { [ "$(wc -l < "$notes")" = "$1" ] || fail "$(wc -l < "$notes") notes instead of $1"; }
close() {
    if [ "$compositor" = hyprland ]; then hyprctl dispatch 'hl.dsp.window.close()'; else swaymsg kill; fi > /dev/null
    sleep 1
}
# As somebody at the keyboard.
shortcut() {
    if [ "$compositor" = hyprland ]; then wtype -M ctrl -k space -m ctrl; else "$loquara" --toggle; fi
}
# With a pause, because a program first has to learn the keys of a new keyboard.
enter() { wtype -s 500 -k Return -s 500; }
wait_for() {
    for _ in $(seq "$1"); do
        if eval "$2"; then return; fi
        sleep 1
    done
    fail "no $2"
}

case $compositor in
    hyprland)
        # Without the picture at the start, and like Omarchy.
        cat > "$XDG_DATA_HOME/hyprland.lua" <<'LUA'
hl.config({ xwayland = { force_zero_scaling = true }, misc = { disable_hyprland_logo = true } })
LUA
        Hyprland -c "$XDG_DATA_HOME/hyprland.lua" --i-am-really-stupid > "$log" 2>&1 &
        wait_for 30 'ls "$XDG_RUNTIME_DIR"/hypr/*/.socket.sock > /dev/null 2>&1'
        HYPRLAND_INSTANCE_SIGNATURE=$(ls "$XDG_RUNTIME_DIR/hypr")
        export HYPRLAND_INSTANCE_SIGNATURE
        sleep 3
        hyprctl monitors -j | jq -e length > /dev/null || fail "no screen"
        [ "$(hyprctl monitors -j | jq length)" != 0 ] || hyprctl output create headless
        ;;
    sway)
        WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c /dev/null > "$log" 2>&1 &
        wait_for 30 'ls "$XDG_RUNTIME_DIR"/sway-ipc.* > /dev/null 2>&1'
        SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*)
        export SWAYSOCK
        ;;
esac
sleep 2
WAYLAND_DISPLAY=$(basename "$(ls -d "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
DISPLAY=$(basename "$(ls -d /tmp/.X11-unix/X* | grep -v '_" | tr X :)
export WAYLAND_DISPLAY DISPLAY
echo "$compositor: $WAYLAND_DISPLAY $DISPLAY"

mkdir -p "$(dirname "$settings")"
echo '{"languages":["pl"]}' > "$settings"
"$loquara" --hidden 2> >(tee loquara-"$compositor".log >&2) &
app=$!
wait_for 120 'find "$XDG_DATA_HOME" -name "model.tzf.verified" | grep -q .'

echo "- into a program of Wayland"
printf 'what was there' | wl-copy
GDK_BACKEND=wayland zenity --entry --text x > entry.txt &
sleep 4
front=$(in_front)
echo "  in front: $front"
shortcut
sleep 9
picture overlay
windows
keeps_focus "$front"
shortcut
sleep 4
picture inserted
has_notes 1
keeps_focus "$front"
[ "$(wl-paste -n)" = "what was there" ] || fail "the clipboard has $(wl-paste -n)"
enter
wait_for 5 'grep -q "Jakiekolwiek korekty" entry.txt'

echo "- into a terminal"
foot -e bash -c "read -r line; echo \"\$line\" > $PWD/terminal.txt" &
sleep 3
shortcut
sleep 9
shortcut
sleep 4
picture terminal
enter
wait_for 5 'grep -q "Jakiekolwiek korekty" terminal.txt'
has_notes 2

echo "- into a program of X11"
GDK_BACKEND=x11 zenity --entry --text x > x11.txt &
sleep 4
shortcut
sleep 9
shortcut
sleep 4
picture x11
close
has_notes 3

echo "- discard"
foot -e sleep 100 &
sleep 2
shortcut
sleep 2
if [ "$compositor" = hyprland ]; then wtype -k Escape; else "$loquara" --discard; fi
sleep 3
has_notes 3

if [ "$compositor" = hyprland ]; then
    echo "- after the settings were read again, and with the command"
    hyprctl reload
    sleep 2
    shortcut
    sleep 9
    "$loquara" --toggle
    sleep 4
    has_notes 4
    kill $app
    wait $app || true
fi
echo "done"
 | tail -1)" | tr X :)
export WAYLAND_DISPLAY DISPLAY
echo "$compositor: $WAYLAND_DISPLAY $DISPLAY"

mkdir -p "$(dirname "$settings")"
echo '{"languages":["pl"]}' > "$settings"
"$loquara" --hidden 2> >(tee loquara-"$compositor".log >&2) &
app=$!
wait_for 120 'find "$XDG_DATA_HOME" -name "model.tzf.verified" | grep -q .'

echo "- into a program of Wayland"
printf 'what was there' | wl-copy
GDK_BACKEND=wayland zenity --entry --text x > entry.txt &
sleep 4
front=$(in_front)
echo "  in front: $front"
shortcut
sleep 9
picture overlay
windows
keeps_focus "$front"
shortcut
sleep 4
picture inserted
has_notes 1
keeps_focus "$front"
[ "$(wl-paste -n)" = "what was there" ] || fail "the clipboard has $(wl-paste -n)"
enter
wait_for 5 'grep -q "Jakiekolwiek korekty" entry.txt'

echo "- into a terminal"
foot -e bash -c "read -r line; echo \"\$line\" > $PWD/terminal.txt" &
sleep 3
shortcut
sleep 9
shortcut
sleep 4
picture terminal
enter
wait_for 5 'grep -q "Jakiekolwiek korekty" terminal.txt'
has_notes 2

echo "- into a program of X11"
GDK_BACKEND=x11 zenity --entry --text x > x11.txt &
sleep 4
shortcut
sleep 9
shortcut
sleep 4
picture x11
close
has_notes 3

echo "- discard"
foot -e sleep 100 &
sleep 2
shortcut
sleep 2
if [ "$compositor" = hyprland ]; then wtype -k Escape; else "$loquara" --discard; fi
sleep 3
has_notes 3

if [ "$compositor" = hyprland ]; then
    echo "- after the settings were read again, and with the command"
    hyprctl reload
    sleep 2
    shortcut
    sleep 9
    "$loquara" --toggle
    sleep 4
    has_notes 4
    kill $app
    wait $app || true
fi
echo "done"
