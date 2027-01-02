#!/bin/bash
# What the finished program costs, under X11 or on macOS: tests/cost.sh <release build>
set -eu
home=$(mktemp -d)
export HOME=$home XDG_DATA_HOME=$home LANG=pl_PL.UTF-8
loquara=$PWD/$1
if [ "$(uname)" = Darwin ]; then
    data="$home/Library/Application Support/io.loquara.native"
else
    data=$home/io.loquara.native
fi
mkdir -p "$data"
echo '{"languages":["en"],"check_updates":false}' > "$data/settings.json" # Or the first start would come before.
for n in $(seq 200); do
    echo "{\"at\":$((1767225600 + n * 3600)),\"text\":\"Note $n with enough words to fill a line or two of the window.\",\"language\":\"en\",\"seconds\":4}"
done > "$data/notes.jsonl"
# In hundredths of a second.
busy() {
    if [ -r "/proc/$1/stat" ]; then
        awk '{ print $14 + $15 }' "/proc/$1/stat"
    else
        ps -o time= -p "$1" | awk -F '[:.]' '{ print ($1 * 60 + $2) * 100 + $3 }'
    fi
}
now() { node -p 'Date.now()'; }
end() { kill "$app"; wait "$app" 2> /dev/null || true; }

"$loquara" & app=$!
for _ in $(seq 120); do
    [ -n "$(find "$data" -name 'model.tzf.verified')" ] && break
    sleep 1
done
sleep 5
end

if command -v xdotool > /dev/null; then
    for _ in 1 2 3 4 5; do
        begun=$(now)
        "$loquara" & app=$!
        until xdotool search --onlyvisible --name '^Loquara$' > /dev/null 2>&1; do :; done
        echo "cost: window after $(($(now) - begun)) ms"
        sleep 1
        end
    done
fi
"$loquara" & app=$!
sleep 10
before=$(busy $app)
sleep 20
echo "cost: idle $((($(busy $app) - before) * 10 / 20)) ms of processor a second"
echo "cost: memory $(($(ps -o rss= -p $app) / 1024)) MB"
end
echo "cost: program $(($(wc -c < "$loquara") / 1024)) KB"
