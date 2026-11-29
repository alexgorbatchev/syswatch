#!/usr/bin/env bash
# Launch a packaged app, save a screenshot and fail unless it draws and stays up.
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
  screencapture -x "$screenshot"
  exit 0
fi

"$stage"/*/bin/syswatch-gui &
app=$!
sleep 15
kill -0 "$app"
xwininfo -root -tree | grep -F '"syswatch"'
import -window root "$screenshot"
colors=$(identify -format "%k" "$screenshot")
echo "$colors colors drawn"
[ "$colors" -gt 50 ]
