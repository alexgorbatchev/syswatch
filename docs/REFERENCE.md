---
created_on: 2026-11-01 23:07
last_modified: 2026-11-28 13:52
status: current
---

# SysWatch reference

For people using the SysWatch app or the `syswatch` command who need the exact
rules behind what is shown. [Back to the README](../README.md).

## The window

```text
1 cpu             aggregate CPU, time axis and vitals
2 mem  │ 3 net    composition and history │ mirrored down/up
4 cores │ 5 disk  one sparkline per core │ throughput and capacity
6 procs           the process tree
```

Panel numbers, titles, totals and keys sit in the panel borders. A taller window
gives its space to processes. A window too small for the panels scrolls.

| Key | Action |
| :--- | :--- |
| `↑` `↓` or `k` `j` | Select a process row |
| `PgUp` `PgDn` | Select a screenful away |
| `Home` `End` | Select the first or last row |
| `Enter` or `Space` | Expand or collapse the row |
| `→` `←` | Expand, collapse the row |
| `1`–`6` | Zoom a panel; again to leave it |
| `Esc` | Close the key list, then leave the zoomed panel |
| `p` | Pause or resume sampling |
| `?` | Show or hide the keys |
| `q`, `Ctrl`/`Cmd` with `Q`, `W` or `C` | Quit |

Click a row to select it, double-click it to expand it, and click a panel's
number to zoom it.

## Graphs

Every graph holds one sample per column and fills from the right. Peaks and
averages cover exactly the visible samples. A time label is the span the whole
axis covers, from measured sample times, and shows `--` before two samples exist.

CPU and memory use fixed axes, so the space above the trace is headroom. Network
and disk scale to their visible peak; the scale rises at once and falls slowly.
Download and upload mirror around one axis and share one scale. Core and Recent
sparklines use a square-root scale so light activity stays visible.

Graph colour follows height. Throughput runs from faint to bright because busy is
not bad. Temperature, memory, swap and disk capacity meters run green to red.

Pressure (`psi`) is Linux pressure stall information averaged over ten seconds:
time at least some tasks waited, not a percentage of slowdown. It turns red at
10% and shows `--` where the platform has none.

## Process tree

Rows run repository → checkout → tool → helpers and PIDs. A known working
directory outside Git gets its own row; processes without one group by
application. The filesystem root is not a location. The app and
`syswatch procs tree` show the same tree; the command expands all of it.

In the app, click a chevron or double-click a row to open or close it. The
command branches every row with gray `├─` and `╰─`. Project, directory and
container rows stay expandable with a single PID; application and helper rows
with one PID become that process.

### Columns

- **PROCS** counts processes, blank for one. **PID** appears on single processes.
- **CPU** is a whole-machine percentage: one busy core of eight is 13%. It is
  amber from 30% and red from 70%.
- **MEM** is resident memory summed over the row, gray below 1 GB (1024³ bytes).
- **RECENT** is a top-level row's CPU history. Deeper rows have none.

Labels are gray below 10% CPU, normal from 10% and red from 30%. Container IDs,
`(deleted)` and `[system]` stay gray. `(deleted)` means the running executable
was removed or replaced on disk.

Process CPU and memory refresh about every three seconds and CPU covers that
whole interval. Aggregate readings refresh every second.

### Order

Tools sort before system-only groups, then by descending 5% CPU band. Within a
band repositories come first; rows then sort by name, with `~` paths first. The
selection follows its process: into a group when a singleton becomes one, or to a
nearby row when it exits.

`[system]` marks rows made only of operating system and session helpers such as
systemd, sshd, ssh-agent, gpg-agent and D-Bus. Executable names decide, not
ownership, service status or location. Databases, containers, virtual machines
and development tools are not system rows.

### Projects

Each process belongs to the repository containing its own working directory.
Network origins group by host and repository, read from local Git configuration
without contacting the remote. Repositories without one combine by directory
name. Checkout rows distinguish worktrees and combine their subdirectories.
Projects combine users; details list them. Discovery is cached for 30 seconds.

### Tools and helpers

Parent processes attribute helpers to the tool that started them within a
location. A helper in another location counts there, and its details name the
owning tool. Login shells, session managers, terminals, multiplexers and system
helpers end the chain, as do missing, newer or cyclic parents; orphans therefore
appear on their own.

Applications are identified by executable or macOS bundle name, falling back to
the process name, across users and installed versions. A Node tool's own process
title identifies it. Command-line text never does.

### Containers

On Linux, Docker takes precedence over projects: Docker → container → PIDs.
Membership comes from host cgroups or Docker's `moby` containerd shims, without
the Docker socket. Docker's daemon, CLI and proxies share the group; unrelated
containerd workloads do not. Containers inside a virtual machine are not visible
as host processes.

### Details

The two lines above the tree describe the selection: owners and executables for a
group; parent, user, threads, state, virtual size, working directory, owning tool
and command for a process.

## Command

`syswatch procs tree` measures CPU for `--interval` milliseconds (100–5000,
default 1000) and prints every row. `AGENT=1` prints one bullet per row; see the
[agent skill](../skills/syswatch/SKILL.md) for its format. Human output uses Nerd
Font icons and is coloured on a terminal unless `NO_COLOR` is set.

## Platforms

macOS and Linux. Text from processes, files and devices is stripped of control
and bidirectional characters before display. Missing readings are left out or
shown as `--`; SysWatch never estimates them.

## Architecture

- `crates/core` samples the machine, groups processes and builds presentation
  models with semantic tones. It has no UI dependency.
- `crates/gui` draws those models with GPUI. A collector thread hands over the
  newest sample; an unread one is replaced.
- `crates/cli` prints them.
