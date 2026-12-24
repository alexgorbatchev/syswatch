#!/usr/bin/env bash
# Launch a packaged app, save a screenshot and fail unless it draws and stays up.
# Where macOS allows no screenshot, as over SSH, its window has to be on the screen.
set -euo pipefail

if [ "$(uname -s)" = Linux ] && [ -z "${DISPLAY:-}" ]; then
  exec xvfb-run -a -s "-screen 0 1400x940x24" "$0" "$@"
fi
archive=$1 screenshot=$2
stage=$(mktemp -d)
app=
cleanup() {
  [ -z "$app" ] || kill "$app" 2>/dev/null || true
  rm -rf "$stage"
}
trap cleanup EXIT
tar xzf "$archive" -C "$stage"

if [ "$(uname -s)" = Darwin ]; then
  codesign --verify --strict "$stage/SysWatch.app"
  "$stage/SysWatch.app/Contents/MacOS/syswatch-gui" &
  app=$!
  sleep 15
  kill -0 "$app"
  if ! perl -e 'alarm 15; exec @ARGV' agent-snip screen capture -o "$screenshot"; then
    echo "agent-snip screen capture timed out or needs macOS Screen Recording permission; falling back to screencapture -x" >&2
    if ! screencapture -x "$screenshot"; then
      echo "no picture of the app: allow Screen Recording, or run this at the Mac" >&2
      swift "$(dirname "$0")/mac-window.swift" "$app"
    fi
  fi
  exit 0
fi

"$stage"/*/bin/syswatch-gui &
app=$!
sleep 15
kill -0 "$app"
window=$(xwininfo -root -tree | grep -F '"syswatch"' | head -n 1)
echo "$window"
capture=$(agent-snip screen capture -o "$screenshot" --json)
echo "$capture"
box=$(jq -rn --arg line "$window" --argjson cap "$capture" '
  ($line | capture("(?<w>[0-9]+)x(?<h>[0-9]+)(?<x>[+-][0-9]+)(?<y>[+-][0-9]+)")) as $m
  | ($m.x | sub("^\\+"; "") | tonumber) as $x | ($m.y | sub("^\\+"; "") | tonumber) as $y
  | ($m.w | tonumber) as $w | ($m.h | tonumber) as $h
  | ([0, $x] | max) as $x0 | ([0, $y] | max) as $y0
  | ([$cap.width, $x + $w] | min) as $x1 | ([$cap.height, $y + $h] | min) as $y1
  | ($x1 - $x0) as $bw | ($y1 - $y0) as $bh
  | if $bw > 64 and $bh > 64 then
      "\($x0 + 24),\($y0 + 24),\($bw - 48),\($bh - 48)"
    elif $bw > 0 and $bh > 0 then
      "\($x0),\($y0),\($bw),\($bh)"
    else
      error("syswatch window is outside the captured display")
    end
')
probe=$(agent-snip image probe "$screenshot" --box "$box" --json)
echo "$probe"
printf '%s' "$probe" | jq -e '
  .background != .foreground
  and .horizontal_span != null
  and .vertical_span != null
  and (.horizontal_span[1] - .horizontal_span[0]) > 100
  and (.vertical_span[1] - .vertical_span[0]) > 100
' >/dev/null
