#!/usr/bin/env bash
# Record where the idle app spends its time, with call stacks.
#
#   record.sh <binary> <seconds> <display-number> <out> [fp|dwarf]
#
# Opens the app on a private Xvfb display with an empty configuration, records
# it with perf after 15 s, and writes <out>.data and <out>.stacks.txt, which
# the Python scripts beside this one read. Prints the samples of each thread
# with its number.
#
# `fp` (the default) follows frame pointers and needs a binary built with them;
# AGENTS.md beside this script tells how. `dwarf` works on any binary with
# symbols but loses the callers of the deep stacks drawing makes. perf runs
# through `sudo -n`.
set -euo pipefail
binary=$1 seconds=$2 display=:$3 out=$4 stacks=${5:-fp}
case $stacks in
  fp) graph=fp ;;
  dwarf) graph=dwarf,16384 ;;
  *) echo "stacks are fp or dwarf, not $stacks" >&2; exit 2 ;;
esac
config=$(mktemp -d)
Xvfb "$display" -screen 0 1600x1000x24 >/dev/null 2>&1 &
server=$!
sleep 2
DISPLAY=$display XDG_CONFIG_HOME=$config "$binary" >/dev/null 2>&1 &
app=$!
trap 'kill $app $server 2>/dev/null || true; rm -rf "$config"' EXIT
sleep 15
sudo -n perf record -F 6999 --call-graph "$graph" -p "$app" -o "$out.data" -- sleep "$seconds" >/dev/null 2>&1 || true
sudo -n chown "$(id -u)" "$out.data"
# Kernel symbols are told to root alone.
sudo -n perf script -f -i "$out.data" -F comm,tid,time,period,event,ip,sym,dso --no-inline 2>/dev/null >"$out.stacks.txt"
echo "samples of each thread, of process $app:"
grep -vE '^[[:space:]]|^$' "$out.stacks.txt" | sed -E 's/^(.+[^ ]) +([0-9]+) +[0-9.]+:.*/\2 \1/' | sort | uniq -c | sort -rn
