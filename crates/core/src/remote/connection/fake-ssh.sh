#!/bin/sh
# Stands in for ssh in tests, through a symlink in a directory of their own. It
# runs the remote command here, with that directory's home and bin.
here=$(dirname "$0")
printf '%s\n' "$@" >"$here/arguments"
if test -x "$here/login"; then
  "$here/login" || exit 255
fi
# The tools of any host, without whatever else this machine has installed.
mkdir -p "$here/tools"
for tool in sh cat chmod head mkdir mv rm sleep uname wc; do
  ln -sf "$(command -v $tool)" "$here/tools/$tool"
done
for command; do :; done
HOME="$here/home" PATH="$here/bin:$here/tools" exec sh -c "$command"
