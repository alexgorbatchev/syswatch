#!/usr/bin/env bash
set -euo pipefail

binary=${1:-}
warmup=${2:-60}
duration=${3:-40}
budget_bytes=100000000

if [[ $# -gt 3 || ! -f $binary || ! -x $binary || ! $warmup =~ ^[1-9][0-9]*$ || ! $duration =~ ^[1-9][0-9]*$ ]]; then
    echo 'Usage: idle-memory.sh <release-binary> [warmup-seconds] [sample-seconds]' >&2
    exit 2
fi
if [[ -z ${DISPLAY:-} || ! -r /proc/uptime ]]; then
    echo 'Idle measurement requires Linux and an X11 display. Run just idle-memory to start Xvfb.' >&2
    exit 2
fi
if [[ $binary != /* ]]; then
    binary=$PWD/$binary
fi

run=$(mktemp -d "${TMPDIR:-/tmp}/syswatch-idle-XXXXXX") || exit 2
app=
cleanup() {
    if [[ -n $app ]]; then
        kill -TERM -- "-$app" 2>/dev/null || kill -TERM "$app" 2>/dev/null || true
        for attempt in {1..10}; do
            kill -0 -- "-$app" 2>/dev/null || break
            sleep 0.1
        done
        kill -KILL -- "-$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
    fi
    rm -rf -- "$run"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

measurement_failed() {
    echo 'Could not measure the running SysWatch window.' >&2
    cat "$run/app.log" >&2
    exit 2
}

cpu_ticks() {
    # Strip PID and the parenthesized name. The remaining fields start at state.
    awk '{ sub(/^.*\) /, ""); print $12 + $13 }' "/proc/$app/stat"
}

rss_kib() {
    awk '$1 == "Rss:" { print $2; found = 1; exit } END { if (!found) exit 1 }' "/proc/$app/smaps_rollup"
}

setsid env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET XDG_CONFIG_HOME="$run/config" \
    XDG_CACHE_HOME="$run/cache" "$binary" >"$run/app.log" 2>&1 &
app=$!
sleep "$warmup"
if ! xwininfo -root -tree | grep -F '"SysWatch":' >/dev/null; then
    measurement_failed
fi

ticks_per_second=$(getconf CLK_TCK) || measurement_failed
start_cpu=$(cpu_ticks) || measurement_failed
read -r start_time _ </proc/uptime
peak=0
for ((sample = 0; sample <= duration; sample++)); do
    rss=$(rss_kib) || measurement_failed
    if ((rss > peak)); then
        peak=$rss
    fi
    if ((sample < duration)); then
        sleep 1
    fi
done
read -r end_time _ </proc/uptime
end_cpu=$(cpu_ticks) || measurement_failed
peak_bytes=$((peak * 1024))

awk -v ticks="$((end_cpu - start_cpu))" -v hz="$ticks_per_second" \
    -v start="$start_time" -v end="$end_time" -v bytes="$peak_bytes" 'BEGIN {
        printf "Idle CPU: %.2f%% of one core\n", 100 * ticks / hz / (end - start)
        printf "Peak idle RSS: %.2f MB (%.2f MiB)\n", bytes / 1000000, bytes / 1048576
    }'

if ((peak_bytes > budget_bytes)); then
    echo 'FAIL: peak idle RSS exceeds 100 MB.' >&2
    exit 1
fi
echo 'PASS: peak idle RSS is within 100 MB.'
