#!/bin/bash
# Size and idle memory of each program named.
work=$(mktemp -d)
export XDG_DATA_HOME=$work
if [ "$RUNNER_OS" = Windows ]; then LOCALAPPDATA=$(cygpath -w "$work"); export LOCALAPPDATA; fi
data=$work/io.loquara.native
mkdir -p "$data"
echo '{"languages":["en"]}' > "$data/settings.json"
for round in warm 1 2 3; do
    for program in "$@"; do
        "$program" --hidden 2> /dev/null &
        app=$!
        for _ in $(seq 120); do [ -n "$(find "$data" -name 'model.tzf.verified')" ] && break; sleep 1; done
        sleep 15
        if [ "$RUNNER_OS" = Windows ]; then
            memory=$(powershell -NoProfile -Command '$p = Get-Process loquara; "private {0:n2} MB, working set {1:n2} MB, {2} threads" -f ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB), $p.Threads.Count')
        else
            memory=$(awk '/^(Pss|Private_Dirty|Rss):/ { printf "%s %.2f MB, ", $1, $2 / 1024 }' /proc/$app/smaps_rollup; ls /proc/$app/task | wc -l)
        fi
        echo "$round $program: $(stat -c %s "$program") bytes, $memory"
        kill -9 $app; wait $app 2> /dev/null || true
    done
done
