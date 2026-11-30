#!/usr/bin/env bash
# CPU the app uses with nobody touching it, for each of its threads.
#
#   idle.sh <binary> <seconds> [display-number]
#
# Opens the app on a display of its own (Xvfb) with an empty configuration, lets
# it settle for 15 s, then tells what each thread used over <seconds> as a share
# of one core, and how often the app was woken.
set -euo pipefail
binary=$1 seconds=$2 display=:${3:-77}
config=$(mktemp -d)
Xvfb "$display" -screen 0 1600x1000x24 >/dev/null 2>&1 &
server=$!
sleep 2
DISPLAY=$display XDG_CONFIG_HOME=$config "$binary" >/dev/null 2>&1 &
app=$!
trap 'kill $app $server 2>/dev/null || true; rm -rf "$config"' EXIT
sleep 15
used() { # utime + stime of each thread, in ticks of 10 ms
  for task in /proc/$app/task/*; do
    awk -v tid="${task##*/}" '{ name=$0; sub(/^[^(]*\(/,"",name); sub(/\).*/,"",name); rest=$0; sub(/^.*\) /,"",rest); split(rest,f," "); gsub(/ /,"_",name); print tid, name, f[12], f[13] }' "$task/stat" 2>/dev/null || true
  done
}
switches() { cat /proc/$app/task/*/status 2>/dev/null | awk '/voluntary/ {n+=$2} END {print n}'; }
before=$(used)
from=$(date +%s.%N)
woken=$(switches)
sleep "$seconds"
to=$(date +%s.%N)
after=$(used)
rewoken=$(switches)
awk -v d="$(echo "$to - $from" | bc)" 'NR==FNR { u[$1]=$3; s[$1]=$4; next } { du=$3-u[$1]; ds=$4-s[$1]; if (du+ds>0) printf "%-22s user %5.2f%%  system %5.2f%%\n", $2, du/d, ds/d; tu+=du; ts+=ds } END { printf "%-22s user %5.2f%%  system %5.2f%%  all %5.2f%% of one core\n", "TOTAL", tu/d, ts/d, (tu+ts)/d }' <(echo "$before") <(echo "$after")
echo "context switches per second: $(echo "($rewoken - $woken) / ($to - $from)" | bc)"
grep -E 'VmRSS|Threads' /proc/$app/status
