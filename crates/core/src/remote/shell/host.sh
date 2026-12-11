# Runs at the far end of a connection, in any POSIX sh. It answers one request a
# line and ends with its input. Everything it reads is printed as it is and
# understood by the app; nothing it is sent is ever evaluated.
#
# Set before it: protocol and interval, for a helper, and token, which no
# process here can know. Lines that start with it are this script's own; what
# processes put in their names and arguments cannot pass for them.
export LC_ALL=C TZ=UTC0 PATH="$PATH:/usr/bin:/bin:/usr/sbin:/sbin"
umask 077
helper="$HOME/.cache/syswatch/syswatch"

# On a line of its own, whatever came before it.
mark() { printf '\n@@%s %s\n' "$token" "$*"; }

# Start a helper that speaks the protocol, or return.
speaks() { "$1" serve --protocol "$protocol" --check </dev/null >/dev/null 2>&1; }
run() { speaks "$1" && exec "$1" serve --protocol "$protocol" --interval "$interval"; }

# Read a helper of $1 bytes and put it in place whole, or not at all.
install() {
  mkdir -p "${helper%/*}" &&
    head -c "$1" >"$helper.$$" &&
    test "$(wc -c <"$helper.$$")" -eq "$1" &&
    chmod 700 "$helper.$$" &&
    mv -f "$helper.$$" "$helper" && return
  rm -f "$helper.$$"
  return 1
}

about_linux() {
  mark os
  cat /etc/os-release
  mark hostname
  cat /proc/sys/kernel/hostname
  mark cpuinfo
  grep -m1 '^model name' /proc/cpuinfo
  mark hertz
  getconf CLK_TCK
  mark page
  getconf PAGESIZE
}

system_linux() {
  mark stat
  cat /proc/stat
  mark meminfo
  cat /proc/meminfo
  mark arc
  cat /proc/spl/kstat/zfs/arcstats
  mark loadavg
  cat /proc/loadavg
  mark uptime
  cat /proc/uptime
  mark net
  cat /proc/net/dev
  mark up
  grep -l '^up' /sys/class/net/*/operstate
  mark diskstats
  cat /proc/diskstats
  for resource in cpu memory io; do
    mark "pressure $resource"
    cat "/proc/pressure/$resource"
  done
}

# Only file systems on this machine: a network one that went away hangs df.
disks_linux() {
  mark mounts
  cat /proc/mounts
  mark df
  while read -r device point kind _; do
    # A container's own root is an overlay.
    case $device:$kind:$point in /dev/*) ;; *:zfs:* | *:overlay:/) ;; *) continue ;; esac
    case $kind in squashfs | iso9660) continue ;; esac
    case $point in /run/media/*) ;; /sys* | /proc* | /run*) continue ;; esac
    df -kP "$(printf '%b' "$point")"
  done </proc/mounts
}

# One header before each file tells which process it is of.
processes_linux() {
  mark uptime
  cat /proc/uptime
  mark users
  stat -c '%u %n' /proc/[0-9]*
  mark links
  ls -ln /proc/[0-9]*/exe /proc/[0-9]*/cwd
  mark files
  head -c 4096 /proc/[0-9]*/stat /proc/[0-9]*/cmdline /proc/[0-9]*/cgroup
  workloads_linux
}

# A bounded collection of private, atomically published workload annotations.
workloads_linux() {
  directory="$HOME/.cache/syswatch/workloads"
  test -d "$directory" && test ! -L "$directory" || return
  uid=$(id -u) || return
  case $(stat -c '%u:%a' "$directory") in
    "$uid":[0-7][0145][0145] | "$uid":[0-7][0-7][0145][0145]) ;;
    *) return ;;
  esac
  mark workload-uid
  printf '%s\n' "$uid"
  mark workload-boot
  cat /proc/sys/kernel/random/boot_id || return
  remaining=256
  for note in "$directory"/*.json; do
    test "$remaining" -gt 0 || break
    remaining=$((remaining - 1))
    test -f "$note" && test ! -L "$note" || continue
    filename=${note##*/}
    note_id=${filename%.json}
    case $note_id in '' | *[!a-zA-Z0-9_-]*) continue ;; esac
    test "${#note_id}" -le 80 || continue
    case $(stat -c '%u:%a' "$note") in
      "$uid":[0-7]00 | "$uid":[0-7][0-7]00) ;;
      *) continue ;;
    esac
    mark "workload $note_id"
    head -c 4097 "$note"
  done
}

# Ask local daemons only. A slow daemon or missing optional command must not
# hold up process sampling. The format selects just names, images and Compose.
containers_linux() {
  mark containers
  command -v docker >/dev/null && command -v timeout >/dev/null || return
  configured=
  case ${DOCKER_HOST:-} in unix:///*) configured=${DOCKER_HOST#unix://} ;; esac
  rootless=
  case ${XDG_RUNTIME_DIR:-} in /*) rootless=$XDG_RUNTIME_DIR/docker.sock ;; esac
  system_socket=/var/run/docker.sock
  test "$configured" = "$system_socket" && configured=
  test "$rootless" = "$system_socket" && rootless=
  test "$configured" = "$rootless" && configured=
  for socket in "$configured" "$rootless" "$system_socket"; do
    test -S "$socket" && test -w "$socket" || continue
    DOCKER_CONTEXT= DOCKER_TLS_VERIFY= DOCKER_TLS= timeout -k 1 2 \
      docker --host "unix://$socket" ps --no-trunc --format "$1" | head -c 262144
    printf '\n'
  done
}

about_darwin() {
  mark os
  sw_vers
  mark hostname
  hostname
  mark sysctl
  sysctl hw.memsize hw.ncpu hw.pagesize machdep.cpu.brand_string kern.boottime
}

# The second report of iostat covers the second between the two.
system_darwin() {
  mark iostat
  iostat -w 1 -c 2
  mark vm
  vm_stat
  mark sysctl
  sysctl vm.swapusage vm.loadavg kern.memorystatus_vm_pressure_level
  mark net
  netstat -ibn
  mark up
  ifconfig -lu
  mark io
  ioreg -r -c IOBlockStorageDriver -w 0 -k Statistics | grep Statistics
}

disks_darwin() {
  mark mounts
  mount
  mark df
  mount | sed -n 's/^\(\/dev\/[^ ]*\) on \(.*\) (.*$/\2/p' | while read -r point; do
    df -kP "$point"
  done
}

processes_darwin() {
  mark ps
  ps -axww -o pid=,ppid=,user=,rss=,vsz=,state=,time=,lstart=,comm=
  mark args
  ps -axww -o pid=,args=
  mark cwd
  lsof -a -d cwd -n -P -F pn
}

# The checkout $1 is in and its origin. Only that one setting leaves the host.
repository() {
  dir=$1
  case $dir in /*) ;; *) return ;; esac
  while test ! -e "$dir/.git"; do
    test -n "$dir" || return
    dir=${dir%/*}
  done
  test -n "$dir" || return
  git=$dir/.git
  if test -f "$git"; then
    read -r _ git <"$dir/.git"
    case $git in /*) ;; *) git=$dir/$git ;; esac
  fi
  if test -f "$git/commondir"; then
    read -r common <"$git/commondir"
    case $common in /*) git=$common ;; *) git=$git/$common ;; esac
  fi
  test -f "$git/config" || return
  mark checkout
  (cd "$dir" && pwd -P)
  mark origin
  sed -n '/^\[remote "origin"\]/,/^\[[^r]/s/^[[:space:]]*url[[:space:]]*=[[:space:]]*//p' "$git/config" | head -n 1
}

# $1 is a signal and the rest PIDs with how long after boot, or when, each began.
# Only a process that still began then is signalled.
began() {
  case $system in
    Linux) sed 's/^.*) //' "/proc/$1/stat" | cut -d ' ' -f 20 ;;
    *) printf '%s_' $(ps -o lstart= -p "$1") ;;
  esac
}
signal() {
  signal=$1
  shift
  for target; do
    pid=${target%%:*}
    test "$(began "$pid")" = "${target#*:}" || continue
    said=$(kill -s "$signal" "$pid" 2>&1) || mark "refused $pid $said"
  done
}

system=$(uname -s)
case $system in Linux) on=linux ;; Darwin) on=darwin ;; *) on= ;; esac
installed=-
test -f "$helper" && installed=$(cksum <"$helper" | tr ' ' :)
found=-
command -v syswatch >/dev/null && speaks syswatch && found=path
mark "host $installed $found $system $(uname -m)"

while read -r request rest; do
  case $request in
    run)
      run "$helper"
      run syswatch
      mark unusable
      ;;
    install)
      install "$rest" && run "$helper"
      mark unusable
      ;;
    about)
      mark home
      printf '%s\n' "$HOME"
      mark passwd
      cat /etc/passwd
      "about_$on" 2>/dev/null
      ;;
    system | disks | processes) "${request}_$on" 2>/dev/null ;;
    containers) test "$on" = linux && containers_linux "$rest" 2>/dev/null ;;
    repository) repository "$rest" 2>/dev/null ;;
    # Split on purpose: PIDs and start times hold no spaces.
    signal) signal $rest ;;
  esac
  mark end
done
