---
created_on: 2026-11-01 23:07
last_modified: 2026-11-28 23:45
status: current
---

# SysWatch reference

For people using the SysWatch app or the `syswatch` command who need the exact
rules behind what is shown. [Back to the README](../README.md).

## The window

The toolbar switches between six views. Pressing an overview card also shows its
view, and every view is in the View menu on macOS.

| View | Shows |
| :--- | :--- |
| Overview | A card for CPU, memory, network and disk, and the processes |
| CPU | Use over time, load, temperature, fan, power, pressure and every core |
| Memory | Use over time, used, free and swap, and pressure |
| Network | Download and upload over time, with peaks and averages |
| Disk | Reads and writes over time, and every volume |
| Processes | The process tree alone |

A taller window gives its space to processes, or to a page's chart. Cards stack in
narrower windows, and content that does not fit scrolls. Windows under 900 pixels
wide leave out the CPU history column. The toolbar shows only icons when its
labels do not fit.

Colours follow the system's light or dark appearance. The toolbar is the window's
title bar on macOS and on Linux where the app may draw its own; other Linux window
managers add theirs above it.

| Shortcut | Action |
| :--- | :--- |
| `1`–`6`, with or without `Ctrl`/`Cmd` | Show a view, in toolbar order |
| `Esc` | Close the shortcut list, else show the overview |
| `p` | Pause or resume sampling |
| `?` | Show or hide the shortcuts |
| `↑` `↓` or `k` `j` | Select a process row |
| `PgUp` `PgDn` | Select a screenful away |
| `Home` `End` | Select the first or last row |
| `Enter` or `Space` | Expand or collapse the row |
| `→` `←` | Expand, collapse the row |
| `Ctrl`/`Cmd` with `M` | Minimize the window |
| `Ctrl`/`Cmd` with `W` | Close the window |
| `Ctrl`/`Cmd` with `Q` | Quit |

Click a row to select it and double-click it to expand it. The line under the list
describes the selected row; hover over it to read all of it.

## Charts

Cards and core charts hold the last 60 samples and pages the last 300, with the
newest at the right edge. Lines curve through every sample and never past one, so a
peak on the chart was measured. Peaks and averages cover exactly the visible samples. The
time under a chart is the span its whole axis covers, from measured sample times,
and is blank before two samples exist.

CPU and memory use fixed axes, so the space above the trace is headroom. Network
and disk scale to their visible peak; the scale rises at once and falls slowly.
Download and upload, and reads and writes, mirror around one axis and share one
scale. Core charts and the CPU history column use a square-root scale so light
activity stays visible.

A colour identifies what a chart shows. Cores turn amber from 80%. Memory bars turn
amber from 80% and red from 95%, volumes from 85% and 95%. Free memory never does.
Volumes mounted over each other at one path count once.

Pressure is Linux pressure stall information averaged over ten seconds: time at
least some tasks waited, not a percentage of slowdown. It turns red at 10% and is
left out where the platform has none.

## Process tree

Rows run repository → checkout → tool → helpers and PIDs. A known working
directory outside Git gets its own row; processes without one group by
application. The filesystem root is not a location. The app and
`syswatch procs tree` show the same tree; the command expands all of it.

In the app, click a chevron or double-click a row to open or close it. The
command branches every row with gray `├─` and `└─`. Project, directory and
container rows stay expandable with a single PID; application and helper rows
with one PID become that process.

### Columns

- **Processes** counts processes, blank for one. **PID** appears on single processes.
- **CPU** is a whole-machine percentage: one busy core of eight is 13%. It is
  amber from 30% and red from 70%.
- **Memory** is resident memory summed over the row, gray below 1 GB (1024³ bytes).
- **CPU history** is a top-level row's. Deeper rows have none, and idle rows draw it
  in gray.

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

The two lines under the tree describe the selection: owners and executables for a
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
