#!/usr/bin/env bash
# Count how often the idle app's main thread reads the clock, and from where.
#
#   clock-reads.sh <binary> <display-number> <out.txt>
#
# Tells apart a loop that reads the clock from wake-ups that each read it a few
# times: perf shows both as time in [vdso]. Takes 40 s. <out.txt> holds the
# number of reads in 20 s and the stacks of every sixteenth, as addresses;
# `addr2line -e <binary> -f -C <address minus its map's start>` names one.
set -euo pipefail
binary=$1 display=:$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
build=$(mktemp -d)
config=$(mktemp -d)
cc -O1 -shared -fPIC -o "$build/clock-shim.so" "$here/clock-shim.c" -ldl
Xvfb "$display" -screen 0 1600x1000x24 >/dev/null 2>&1 &
server=$!
sleep 2
CLOCK_READS=$out LD_PRELOAD=$build/clock-shim.so DISPLAY=$display XDG_CONFIG_HOME=$config "$binary" >/dev/null 2>&1 &
app=$!
trap 'kill $app $server 2>/dev/null || true; rm -rf "$config" "$build"' EXIT
sleep 40
head -1 "$out"
