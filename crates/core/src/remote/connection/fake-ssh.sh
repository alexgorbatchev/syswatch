#!/bin/sh
# Stands in for ssh in tests, through a symlink in a directory of their own. It
# runs the remote command here, with that directory's home and bin.
here=$(dirname "$0")
printf '%s\n' "$@" >"$here/arguments"
if test -x "$here/login"; then
  "$here/login" || exit 255
fi
for command; do :; done
HOME="$here/home" PATH="$here/bin:/usr/bin:/bin" exec sh -c "$command"
