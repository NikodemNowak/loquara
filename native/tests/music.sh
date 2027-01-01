#!/bin/bash
# Plays a low and a high tone, dictates, and measures what comes out of the loudspeaker meanwhile and afterwards:
# tests/music.sh pulseaudio|pipewire|macos|windows <rehearsal build> <wav> <usual build>
set -eu
system=$1 rehearsal=$2 usual=$4
export LOQUARA_SOUND=$3
work=$(mktemp -d)
case $system in
macos) data="$HOME/Library/Application Support/io.loquara.native" ;;
windows)
    LOCALAPPDATA=$(cygpath -w "$work")
    LOQUARA_SOUND=$(cygpath -w "$LOQUARA_SOUND")
    export LOCALAPPDATA
    data=$work/io.loquara.native
    ;;
*)
    export XDG_DATA_HOME=$work LANG=en_US.UTF-8
    data=$work/io.loquara.native
    ;;
esac
mkdir -p "$data"

LOW=300 HIGH=5000
ffmpeg -v error -f lavfi -i "aevalsrc=0.2*sin(2*PI*$LOW*t)+0.2*sin(2*PI*$HIGH*t):s=48000:d=900" -ac 2 "$work/tones.wav"

case $system in
pulseaudio | pipewire)
    export XDG_RUNTIME_DIR=$work/run
    mkdir -m 700 "$XDG_RUNTIME_DIR"
    if [ "$system" = pulseaudio ]; then
        pulseaudio --daemonize --exit-idle-time=-1
    else
        pipewire > /dev/null 2>&1 &
        wireplumber > /dev/null 2>&1 &
        pipewire-pulse > /dev/null 2>&1 &
    fi
    for _ in $(seq 20); do pactl info > /dev/null 2>&1 && break; sleep 0.5; done
    pactl load-module module-null-sink sink_name=speakers > /dev/null
    pactl load-module module-null-sink sink_name=voice > /dev/null
    sleep 1
    pactl set-default-sink speakers
    pactl set-default-source voice.monitor
    pactl info
    press() { xdotool key "$1"; }
    play() { paplay --latency-msec=100 "$work/tones.wav" & }
    output=speakers
    record() {
        # 1.5 seconds. Without a latency both programs may take two seconds for the first sound.
        timeout 10 parec --device=$output.monitor --latency-msec=20 --format=s16le --rate=48000 --channels=2 |
            head -c 288000 > "$work/heard.raw"
        ffmpeg -v error -y -f s16le -ar 48000 -ac 2 -i "$work/heard.raw" "$work/heard.wav" < /dev/null
    }
    ;;
macos)
    system_profiler SPAudioDataType
    SwitchAudioSource -t output -s "BlackHole 2ch"
    swiftc -o "$work/press" - <<'SWIFT'
import CoreGraphics
import Foundation
let isEscape = CommandLine.arguments[1] == "Escape"
for isDown in [true, false] {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: isEscape ? 53 : 49, keyDown: isDown)!
    event.flags = isEscape ? [] : .maskAlternate
    event.post(tap: .cghidEventTap)
    usleep(60_000)
}
SWIFT
    press() { "$work/press" "$1"; }
    play() { afplay "$work/tones.wav" & }
    record() { ffmpeg -v error -y -f avfoundation -i ":BlackHole 2ch" -t 1.5 "$work/heard.wav" < /dev/null; }
    ;;
windows)
    cat > "$work/press.ps1" <<'POWERSHELL'
param([byte[]]$Keys)
Add-Type -Name Keys -Namespace Test -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);'
foreach ($flags in 0, 2) {
    foreach ($key in $Keys) { [Test.Keys]::keybd_event($key, 0, $flags, [UIntPtr]::Zero) }
    Start-Sleep -Milliseconds 60
}
POWERSHELL
    press() {
        local keys=0x11,0x20
        if [ "$1" = Escape ]; then keys=0x1B; fi
        powershell -NoProfile -ExecutionPolicy Bypass -Command "& '$(cygpath -w "$work/press.ps1")' -Keys $keys"
    }
    play() { ffplay -v error -nodisp "$(cygpath -w "$work/tones.wav")" < /dev/null & }
    ffmpeg -hide_banner -list_devices true -f dshow -i dummy < /dev/null || true
    record() {
        ffmpeg -v error -y -f dshow -i "audio=CABLE Output (VB-Audio Virtual Cable)" -t 1.5 \
            "$(cygpath -w "$work/heard.wav")" < /dev/null
    }
    ;;
esac

fail() {
    echo "FAILED: $*"
    screencapture -x mac-music-failed.png || true
    sample $app 1 2> /dev/null | grep -B2 -A45 "music" | head -70 || true
    sudo log show --last 90s --style compact --predicate 'subsystem == "com.apple.TCC" AND eventMessage CONTAINS "AudioCapture"' | cut -c1-400 | tail -25 || true
    sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "SELECT service, client, auth_value FROM access WHERE service LIKE '%Audio%' OR service LIKE '%Micro%'" || true
    cat "$work/loquara.log"
    [ ! -f "$data/music.json" ] || cat "$data/music.json"
    exit 1
}
# Decibels of one tone in the recording.
loudness() {
    local only="bandpass=f=$1:width_type=q:w=5"
    ffmpeg -hide_banner -i "$work/heard.wav" -af "$only,$only,atrim=start=0.3,volumedetect" -f null - 2>&1 < /dev/null |
        sed -n 's/.*mean_volume: \(.*\) dB/\1/p'
}
# Changes of both tones since `before`, in decibels.
listen() {
    # On a Mac now and then a recording gets no sound at all, with or without Loquara.
    for _ in 1 2 3; do
        record
        low=$(loudness $LOW) high=$(loudness $HIGH)
        awk "BEGIN { exit !(${low:--99} < -40) }" || break
        echo "  heard nothing, once more"
    done
    if [ "$1" = before ]; then
        low_before=$low high_before=$high
        echo "  before: $low dB and $high dB"
        [ "${low%.*}" -gt -40 ] || fail "nothing is heard"
        return
    fi
    low=$(awk "BEGIN { printf \"%.1f\", $low - ($low_before) }")
    high=$(awk "BEGIN { printf \"%.1f\", $high - ($high_before) }")
    echo "  $1: low tone $low dB, high tone $high dB"
}
within() { awk "BEGIN { exit !($1 >= $2 && $1 <= $3) }" || fail "$1 dB is not between $2 and $3"; }
is_as_before() {
    sleep 1.5
    listen after
    within "$low" -1 1
    within "$high" -1 1
    for _ in $(seq 20); do [ -f "$data/music.json" ] || return 0; sleep 0.1; done
    fail "something is still to be given back"
}
is_muffled() {
    listen meanwhile
    within "$low" -12 -5
    within "$high" -200 -35
}
is_lowered() {
    listen meanwhile
    within "$low" -30 -8
    within "$high" -30 -8
}

begin() { # <build> <what happens to music> [variable=value]
    local program=$1 shortcut=Ctrl+Space
    [ $system != macos ] || shortcut=Alt+Space
    echo "{\"shortcut\":\"$shortcut\",\"languages\":[\"en\"],\"music\":\"$2\"}" > "$data/settings.json"
    env "${3:-_=_}" "$program" --hidden 2>> "$work/loquara.log" &
    app=$!
    for _ in $(seq 120); do
        [ "$(find "$data" -name 'model.tzf.verified' | wc -l)" -ge 1 ] && break
        sleep 1
    done
    sleep 3
}
end() {
    kill -9 $app 2> /dev/null || true
    wait $app 2> /dev/null || true
}
dictate() {
    listen before
    press ctrl+space
    sleep 2.5
}

touch "$work/loquara.log"
play
player=$!
trap 'kill $player 2> /dev/null; cat "$work/loquara.log"' EXIT
sleep 2

if [ $system = macos ]; then
    echo "- muffle, before macOS allows it"
    begin "$rehearsal" muffle
    dictate
    listen meanwhile
    within "$low" -40 1
    press ctrl+space
    is_as_before
    end
    # What somebody does with a click.
    for client in "$PWD/$rehearsal" "$PWD/$usual" /bin/bash "$(ps -o comm= -p $PPID)"; do
        sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "INSERT OR REPLACE INTO access
            (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier, flags)
            VALUES ('kTCCServiceAudioCapture', '$client', 1, 2, 4, 1, 'UNUSED', 0)" || true
    done
    sudo killall tccd || true
    sleep 2
fi

echo "- muffle"
begin "$rehearsal" muffle
dictate
is_muffled
press ctrl+space
is_as_before

echo "- muffle, and discard"
dictate
is_muffled
press Escape
sleep 0.4
press Escape # It has been a longer one by now.
is_as_before

if [ $system = pulseaudio ] || [ $system = pipewire ]; then
    echo "- muffle, and change the output"
    headphones=$(pactl load-module module-null-sink sink_name=headphones)
    dictate
    is_muffled
    pactl set-default-sink headphones
    output=headphones
    sleep 2
    # Still quieter, and heard there.
    listen meanwhile
    within "$low" -30 -5
    within "$high" -200 -8
    press ctrl+space
    is_as_before
    pactl set-default-sink speakers
    pactl unload-module "$headphones"
    output=speakers
    sleep 1
fi

echo "- muffle what starts in the middle of a dictation"
kill $player
sleep 1
press ctrl+space
sleep 2
play
player=$!
sleep 3
is_muffled
press ctrl+space
is_as_before

echo "- muffle, and end badly"
dictate
is_muffled
end
is_as_before

echo "- muffle, and quit"
begin "$rehearsal" muffle LOQUARA_QUIT=7
dictate
is_muffled
wait $app || fail "it did not quit well"
is_as_before

echo "- muffle, without a microphone"
begin "$rehearsal" muffle LOQUARA_SOUND=nowhere
dictate
is_as_before
end

echo "- lower"
begin "$rehearsal" lower
dictate
is_lowered
press ctrl+space
is_as_before

echo "- lower what starts in the middle of a dictation"
kill $player
sleep 1
press ctrl+space
sleep 2
play
player=$!
sleep 3
is_lowered
press ctrl+space
is_as_before

echo "- lower, and end badly"
dictate
is_lowered
end
is_as_before

echo "- leave as it is"
begin "$rehearsal" leave
dictate
listen meanwhile
within "$low" -1 1
within "$high" -1 1
press ctrl+space
is_as_before
end

if [ $system = pulseaudio ] || [ $system = pipewire ]; then
    echo "- leave a call alone"
    cp "$(readlink -f "$(command -v parec)")" "$work/zoom"
    "$work/zoom" --record --device=voice.monitor > /dev/null &
    call=$!
    sleep 1
    begin "$rehearsal" muffle
    dictate
    listen meanwhile
    within "$low" -1 1
    within "$high" -1 1
    press ctrl+space
    is_as_before
    kill $call
    end

    echo "- pause"
    kill $player
    mpv --no-video --really-quiet --ao=pulse "$work/tones.wav" &
    player=$!
    sleep 3
    begin "$rehearsal" pause
    dictate
    listen meanwhile
    within "$low" -200 -40
    press ctrl+space
    is_as_before
    end

    echo "- muffle, with a real microphone"
    begin "$usual" muffle
    listen before
    press ctrl+space
    sleep 1
    paplay --device=voice "$LOQUARA_SOUND" &
    sleep 1.5
    is_muffled
    sleep 8
    press ctrl+space
    is_as_before
    sleep 2
    cat "$data/notes.jsonl"
    [ "$(tail -n 1 "$data/notes.jsonl" | wc -w)" -gt 8 ] || fail "the microphone was not heard"
    end
fi
echo "- done"
