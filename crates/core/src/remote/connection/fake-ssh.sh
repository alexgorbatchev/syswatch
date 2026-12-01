#!/bin/sh
# Stands in for ssh in tests, through a symlink in a directory of their own. It
# runs the remote command here, with that directory's home and bin.
here=$(dirname "$0")
printf '%s\n' "$@" >"$here/arguments"
if test -x "$here/login"; then
  "$here/login" || exit 255
fi
# The tools of any host, without whatever else this machine has installed.
mkdir "$here/tools" 2>/dev/null || test -d "$here/tools" || exit 255
for tool in sh cat chmod cksum cut df getconf grep head hostname ls mkdir mv ps rm sed sleep stat \
  tr uname wc ifconfig ioreg iostat lsof mount netstat sw_vers sysctl vm_stat; do
  path=$(command -v $tool) && ln -sf "$path" "$here/tools/$tool"
done
for command; do :; done
HOME="$here/home" PATH="$here/bin:$here/tools" exec sh -c "$command"
