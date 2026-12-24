---
created_on: 2026-11-01 23:07
last_modified: 2026-12-23 16:00
status: current
---

# SysWatch reference

For people using the SysWatch app or the `syswatch` command who need the exact
rules behind what is shown. [Back to the README](../README.md).

## Installation on Apple Silicon

Open the signed and notarized disk image from the [latest release](https://github.com/alexgorbatchev/syswatch/releases/latest) and drag SysWatch to Applications.

## The window

On macOS, the Dock shows the SysWatch icon for both the app bundle and direct
launches such as `just run`.

The toolbar switches between six views, and [all hosts](#all-hosts) once there are any. Pressing an overview card anywhere but on its
chart also shows its view, and every view is in the View menu on macOS.

| View | Shows |
| :--- | :--- |
| Overview | A card for CPU, memory, network and disk, and the processes |
| CPU | Use over time, load, temperature, fan, power, pressure and every core |
| Memory | Use over time, used, free and swap, and pressure |
| Network | Download and upload over time, with peaks and averages |
| Disk | Reads and writes over time, volume capacity, and [folder usage](#disk-space-analysis) |
| Processes | The process tree alone |

Hover over the percentage in the overview CPU card to see how it measures busy
CPU time. Hover over the load label or value to see what the operating system's
one-minute load average counts. On Linux, the load average also counts tasks in
uninterruptible waits, such as disk I/O.

The overview CPU card shows Power, Temp and Pressure in that order below the
core bars. The readings wrap if they need more room. An unavailable reading
shows `N/A`. Hover over its label or value to see why it is unavailable.
Per-core bars on the overview and per-core charts on the CPU page use the CPU
accent below 80% utilisation, amber from 80% to below 95%, and red from 95%.

A taller window gives its space to processes, or to a page's chart. Cards stack in
narrower windows, and content that does not fit scrolls. Lists under 900 pixels
wide leave out the CPU history column. The toolbar shows only icons when its
labels do not fit.

Colours follow the system's light or dark appearance. The toolbar is the window's
title bar on macOS and on Linux where the app may draw its own; other Linux window
managers add theirs above it. The toolbar shows SysWatch's
whole-machine CPU usage (warning from 10% and red from 30%) and resident memory
at the right, before the uptime.
The values come from the SysWatch row in the latest local process tree, including
any helpers grouped into that row. The readout stays live while viewing another
host or the past. The toolbar shows this computer's uptime at widths of
1120 pixels or more. For remote hosts, the host bar shows uptime. Windows under
760 pixels wide leave out the self-usage readout.

| Shortcut | Action |
| :--- | :--- |
| `1`–`6`, with or without `Ctrl`/`Cmd` | Show a view of one computer, in toolbar order |
| `0`, with or without `Ctrl`/`Cmd` | Show all hosts |
| `Esc` | Close the shortcut list, else leave the past, else show the overview |
| `[` `]` | Look at an earlier, a later moment |
| `p` | Pause or resume sampling |
| `?` | Show or hide the shortcuts |
| `/` or `Ctrl`/`Cmd`+`F` | Find processes |
| `↑` `↓` or `k` `j` | Select a process row |
| `Shift` with `↑` `↓` `Home` `End` | Select every row on the way |
| `PgUp` `PgDn` | Select a screenful away |
| `Ctrl`+`U` or `Ctrl`+`D` | Select half a screenful up or down |
| `Home` / `gg`, `End` / `G` | Select the first or last row |
| `Enter` or `Space` | Expand or collapse the row |
| `→` / `l`, `←` / `h` | Expand or collapse the row |
| `Option`/`Alt` with `→` or `←` | Expand or collapse the row and every branch beneath it |
| `Shift` with `F10`, or the menu key | Open the row's menu |
| `Ctrl`/`Cmd` with `N` | Add a host |
| `Ctrl`/`Cmd` with `,` | Show the settings |
| `Ctrl`/`Cmd` with `M` | Minimize the window |
| `Ctrl`/`Cmd` with `W` | Close the window |
| `Ctrl`/`Cmd` with `Q` | Quit |

Click a row to select it and double-click it to expand it. `Shift` with a click
selects every row from the last one clicked, and `Ctrl`/`Cmd` with a click adds a row or
leaves it out. Hold `Cmd` on macOS or `Ctrl` elsewhere and click the chevron
to expand or collapse the entire branch in the process list, All Hosts, or the details tree.
[Details](#details) of what is selected are always open beside the list,
or under it in windows less than 960 pixels wide. The first row is selected at first.

## Row menu

Right-click a row to select it and open its menu. Right-click one of several selected
rows for a menu of them all, which copies their names and PIDs and signals their
processes. Branch actions show their keyboard shortcuts beside the labels.

| Item | Does |
| :--- | :--- |
| Kill | Sends a signal to every process in the row, or in all selected rows |
| Expand, Collapse | Opens or closes the row |
| Expand All, Collapse All | Does the same to every row under it |
| Copy Name, Copy Path | Copies the row's name, or the whole path it stands for |
| Copy PID, Copy PIDs | Copies the PID, or those of all its processes with spaces between them |
| Copy Command | Copies the command line of the process, or of the one that started all others of a program |
| Copy Program Path, Copy Folder Path, Copy Container ID | Copies these where the row has one |
| Copy Details | Copies all that the details tell, as lines of text |
| Find by This Name | Finds rows with the name |
| Show Parent | Selects the process that started this one |
| Open Folder | Opens the process's working directory, or the folder, checkout or only checkout the row stands for |
| Show Program in Files (Finder on macOS) | Shows the one program the row's processes run, while it is still on disk |

Each signal has its name at the right edge, and a tooltip that says what it does and what
programs usually do on it. It shows beside the menu once the pointer or the keyboard rests
on the signal.

| Signal | Does |
| :--- | :--- |
| Terminate (`SIGTERM`) | Asks the process to exit; most programs clean up first |
| Force Quit (`SIGKILL`) | Ends it at once; no program can catch or ignore this |
| Interrupt (`SIGINT`) | Interrupts it, as Ctrl-C does; most programs exit |
| Hang Up (`SIGHUP`) | Tells it that its terminal closed; many services reload their configuration, and most other programs exit |
| Quit with Core Dump (`SIGQUIT`) | Asks it to quit, as Ctrl-\ does; most programs end, and may leave a core dump |
| Abort (`SIGABRT`) | Ends it as if it had crashed; it may leave a core dump |
| Pause (`SIGSTOP`) | Halts it until it is resumed; no program can catch or ignore this |
| Resume (`SIGCONT`) | Lets it go on where it halted |
| User Signal 1, User Signal 2 (`SIGUSR1`, `SIGUSR2`) | Does what the program has them for, or ends it |

Terminate sends SIGTERM immediately. Other signals ask first, say what they do, and
name how many processes they go to and where, in bold. Enter sends the signal; Tab
moves to Cancel, and Escape closes the question. The process tree shows Terminating
while it waits for an exit. Point at the info icon for the reason a signal was refused
or to see that the process was still running after six seconds. Closed groups show
the status of their processes.
Signals go to the processes the row had when its menu opened. A process that exited since
is skipped, even if another one has its PID by then: the start time must match. PID 1
is always refused. A message lists the processes that could not be signalled and why;
SysWatch has only your own permissions.

On another computer folders and programs cannot be opened, and nothing can be
signalled while it is not connected.

## Other computers

The computer menu sits immediately after Processes in the toolbar’s view button
group. One border surrounds the whole group, and the menu button is the same
height as the views. It shows this computer and the saved hosts. Choosing a host connects to it,
and it stays connected while others are shown. Each computer keeps its own history,
selection and pause. A bar over the views names the host they are
of, with its system, uptime and whether it is measured by SysWatch or with the host's
own commands, and leads back to this computer. Where SysWatch can be installed, the bar
offers it with a button whose tooltip tells what it adds.

### Adding hosts

- **SSH config** lists the hosts `~/.ssh/config` and the files it includes name,
  without patterns. Everything about them is read from there when connecting.
- **Custom** takes a host and, where your SSH config does not say, a port, user,
  private key and hosts to connect through (as `ssh -J` takes them). The name defaults
  to the details. `Host` and `Match` sections of your SSH config still apply.

Values that `ssh` or a shell could read as anything but that detail are refused.
Manage Hosts changes and removes saved hosts; changing one disconnects it. They are
saved in a [configuration file](#configuration).

### Connecting

SysWatch runs the `ssh` on your `PATH`, so keys, agents, jump hosts and host keys work
as they do in a terminal. Passwords, passphrases and unknown host keys are asked for
in the window, for the computer named in its title, and are passed to `ssh` without
being saved. Forwarding, remote commands and local commands your SSH config sets up
are turned off, and an existing shared connection is used but never created.

A host that does not answer fails after 20 seconds, and a lost one is noticed within a
minute. The last readings stay on screen under a notice. Hover over the warning to see
the SSH error on separate lines. Use the notice's **Connect** button or the computer
menu to try again.

### How a host is measured

Nothing has to be installed. A short shell script, sent over the connection and
never stored, answers each request with what the host's own commands print: `/proc`
on Linux, and `ps`, `vm_stat`, `netstat`, `ioreg`, `iostat` and `lsof` on macOS. Any
POSIX shell will do, busybox's included. Processes refresh every three seconds,
volumes every fifteen, and checkouts every thirty. Only a checkout's path and the
address of its `origin` are read from it, and credentials in that address are
dropped. Network file systems are left out, because one that went away would stop
the script.

Temperatures, fans and power are not measured this way. On macOS neither is the use
of each core or, for other users' processes, their working directory; programs go
by the name they were started with, and a reading takes a second there. Other systems are not measured.

**Install SysWatch** in the computer menu or on the host's bar adds what is missing. It puts this
package's copy at `~/.cache/syswatch/syswatch` on the host, readable by that user
alone, and starts it as `syswatch serve`, which speaks over the connection, opens no
port and ends with it. Whenever the app connects and the copy there is not identical
to its own, it is replaced. Packages carry copies for Linux and macOS on x86_64 and
aarch64. A copy that does not run there is reported and the host is measured as
before. Delete the directory to go back. A `syswatch` on the host's `PATH` that
speaks the app's protocol is used too, and never replaced.

The connecting user's permissions on the host decide what can be read and ended there.
Host names, process names and everything else a host reports are cleaned as local
ones are, and lines its processes put in their names or arguments cannot pass for the
script's.

### All Hosts

All Hosts, in the toolbar and the computer menu, shows this computer and every saved
host at once: a tile for each, over the processes of them all.

Opening it connects to the hosts it is not connected to, without asking anything. A
host that needs a password, a passphrase or a new host key says why on its tile and
waits for its Connect button; opening the host itself asks as well. Tiles fill rows
of equal length, as many as the window's width needs.

A tile has CPU, memory and network over time, download above and
upload below the line, and the fullest volume as a bar. Press it to show that computer.
All Hosts shows the present, also of a computer that is being looked back at, and `p`
pauses every one of them.

The list puts a repository, container host or application that is on several computers
in one row, with a row for each computer under it and that computer's own tree under
that. Local repositories match by name and directories by how they are written from the
home directory. CPU is each computer's share of itself, so every computer has a column
and none are added up. Where the columns do not fit, the
busiest computer and its CPU are shown instead. Lists with more room have the lines of
each row, its CPU on every computer and its memory on all of them. Computers that are not connected are
left out of the list. A row's menu shows its computer and ends its processes, on every
computer it is on. Where a signal asks first, the dialog says how many processes are
on each computer.

## Disk space analysis

Open **Disk → Analyze space** on a local or SSH host and press **Scan**.
The folder starts at `~`, the home directory of the account running the scan.
Enter an absolute path or a path beginning with `~/` to inspect another
folder. The list shows immediate children first. The map and list update as
the scan adds bytes from deeper entries. Each folder's size includes its
descendants. **Last modified** shows the newest modification date in the
folder and its scanned descendants, in UTC. That date can advance while the
scan runs. Click a folder in the map or list to scan its own contents. **Up**
restores the parent's saved results. If you opened a child during a scan,
the saved parent results include the entries collected before you left.
**Scan** refreshes the current folder, and **Disk activity** returns to the charts.

The map sizes tiles by allocated bytes. The list includes smaller entries
that share an **Other usage** tile with the folder's own allocation.
Scans count each hard-linked inode once within the current scan. For example,
if Bun linked a package file into both its cache and `node_modules`, the
first copy encountered gets the bytes. Scans leave nested mounts and symlink
targets outside the scope and label results as partial if entries cannot be
read. Hard links, copy-on-write clones and snapshots can make actual
reclaimable space differ from a scan's totals.

Scans run on demand while monitoring continues. **Cancel** stops the walk and
leaves the results collected so far visible. The analyzer keeps rows for the
current folder's immediate children and the parents you navigated through.
It rolls up deeper entries as it scans.
The SSH scan uses the selected host's system SSH configuration and built-in tools.
If SSH asks for a password or key confirmation, the app shows its SSH prompt.
The scan reads metadata and keeps results in memory.

### On a phone

The phone app, for Android 8 and later, shows other computers and nothing of the phone.
It reaches them over SSH by itself and measures them with their own commands, like the
desktop app where nothing is installed. Each host is a tile; a press opens its processes
and a press on one of those what is known of it, what it used and the signals it can be
sent, after a confirmation. CPU, Memory, Age and Default sort. Hosts are connected while
the app is on screen; one that fails is tried again for about two minutes, and then when
**Connect** is pressed.

To hand it the hosts, open Hosts on the desktop, press **Connect a Phone…**, choose the
computer in the phone app under **From your computer**, or type the address it shows, and
type the code. This computer listens, on port 7227 or another it tells, and announces
itself on the local network only while that dialog is open. The code makes an encrypted
connection that nobody between can read. It serves one phone, and after three wrong tries
there is another. The phone gets the names of the hosts, how they are reached and the
keys they are known by. Passwords and private keys never leave the computer. A host
reached through a proxy command is left out. Handing hosts over again replaces those this
computer handed over before.

Where no desktop app runs, such as on a server reached over SSH, `syswatch phone` does the
same from the command line: it prints the code and the address to type, and hands the phone
this computer, as the current user at its address and SSH port (`--address`,
`--ssh-port`), together with any hosts saved here. Once a phone has taken them, it asks
whether the phone may sign in, or does not ask with `--let-in`, and then adds its key as
**Let It Sign In** does, to this computer's `~/.ssh/authorized_keys` first.

The phone signs in with a key of its own. **Let It Sign In**, in the same dialog, adds it
to `~/.ssh/authorized_keys` on each host and on those that lead there, as one that may run
commands but gets no terminal and forwards nothing, except through hosts that lead to
others. Nothing is added without that press, and a host that would ask for a password is
told as one that did not take it. To take the key away, remove the line that ends in
`syswatch-` and the phone's model. Hosts can also be typed on the phone, and their
passwords entered there; they are not saved. A host that is not known yet shows its key to
agree to, and one that has another key than it is known by is refused.

The last tile of the first screen tells which version of the app is installed. **Check for
Updates** asks GitHub for the latest release, and only that press does: the app never looks
by itself. A newer version is shown under the installed one, with its size and what
changed. **Update** downloads it, checks it against the release and has Android put it in
place of the installed one. The first time, Android has to be told to allow that, in a
screen the app opens, and it may ask for a confirmation. The app closes at the end. Android 17
opens it again; earlier versions leave that to you. Hosts and the phone's key stay. A version found once is offered again
after a restart without asking GitHub.

`just mobile package` builds `dist/syswatch.apk`, with the Android SDK and NDK. It is
signed with the key `ANDROID_KEYSTORE` names, or one made in `.state/` the first time.
Android replaces an installed app only with a later build of the same key, so a phone with
a package built after the latest release is told that it has the newest version.

## Charts

Charts for a machine share a linear time axis. Equal widths represent equal amounts
of time, with the newest reading at the right. The axis starts at one minute and grows
with the available data up to the **Keep** range in Settings. The most recent five
minutes retain individual readings. Older chart readings are kept in ten-second steps.

Lines curve through every point and never past one. Every point of a chart stands for the
same length of time, its share of the axis rounded up to one of a few lengths and never
shorter than ten seconds once older steps are on the axis, so the line is equally dense
from end to end. A point is the highest sample of those it stands for, recent or older. Peaks are the highest point
visible, and averages are of every sample visible. The labels below a chart show the
time covered by its axis.

Under **Charts** in Settings, the overview's cards, subsystem pages, All Hosts
tiles and the CPU and memory cards in process details are drawn as **Lines**
(the default), **3 px bars** or **5 px bars**. In either bar mode, process rows
and the small CPU core charts use **1 px** bars.
The CPU and memory cards in process details use faint horizontal guides behind
their histories.
Adjacent bars are 1 px apart across all charts, with the width and gap rounded to
device pixels.
Bars are only a way of drawing: the history, the axis, the readouts under the pointer
and the press that picks a moment are the same. The pointer guide moves freely and
shows a 3 px dot at the tip of each solid bar it crosses.

In machine history charts, each bar spans the same amount of time. The duration
comes from the bar pitch, the chart width and the time the axis covers. If the
duration is shorter than the interval between stored points, the chart can draw
between them. Bars start at multiples of their duration. While the chart width
and time span are fixed, finished bars keep their heights and the chart advances
one bar at a time. A 5 px bar spans more time than a 3 px bar. A bar stays visible
at the left edge while its time falls within the window and its full width fits.
For bars at least as long as a history point, the chart interpolates up to two
empty bars between readings at most three bar intervals and one minute apart.
Longer interruptions remain visible. A finished bar is as high as the highest
reading it stood for, drawn fainter. The newest bar, which is not over yet, is as high as the
newest reading and moves up and down with it, in full colour, while a cap above it holds the
highest reading of its time, which only rises until the bar is over. Bars have a corner
of 1 px, round at the end they grow to and square at their baseline: the top of a chart
that grows up, and the top of the upper half and the bottom of the lower half of Network and
Disk, whose bars keep clear of the middle of their chart.

CPU and memory use fixed axes, so the space above the trace is headroom. Network
and disk scale to their visible peak; the scale rises at once and falls slowly.
Download and upload, and reads and writes, mirror around one axis and share one
scale. CPU core charts and the CPU and memory histories for process rows use a
square-root scale so light activity stays visible.

A colour identifies what a chart shows. Cores turn amber from 80%. Memory bars turn
amber from 80% and red from 95%, volumes from 85% and 95%. Free memory never does.
Volumes mounted over each other at one path count once.
On macOS the volumes of one APFS container share its space, so the container counts
once, under the mount point nearest the root: `/` stands for the system and its data
volume. There the Disk panel is named after the startup disk, the volume at `/`;
elsewhere after the largest volume. Reads and writes are of every drive.

Pressure is Linux pressure stall information averaged over ten seconds: time at
least some tasks waited, not a percentage of slowdown. It turns red at 10% and is
left out where the platform has none.

Point at a chart to read the value on its curve at that time. Between chart points,
the readout follows the interpolated line. Every chart in the view marks the same time,
with a line, and a dot on each curve where the charts are lines.

## History

Press a chart to see the computer as it was then: every view, the processes with
their tree, and the details of each. A strip under the toolbar names the moment, with
buttons to earlier and later ones and back to the present; `[`, `]` and `Esc` do the
same. `[` also looks back from the present. The process list names the moment too.

Charts stay where they were when the moment was picked and mark it. Measuring and
recording go on meanwhile, each computer on its own, and a host that was lost can still
be looked back at. Processes of the past cannot be ended, as they may be others by now.
The lines of rows show what led up to the moment, as charts do.

The settings, in the computer menu and in the SysWatch menu on macOS, choose how close
moments are and how long they are kept:

| Setting | Choices | Default |
| :--- | :--- | :--- |
| Record every | 1, 2, 5, 10 or 30 seconds | 5 seconds |
| Keep | Off, 15, 30, 45, 60 or 120 minutes | 60 minutes |

Click a chart to inspect the last snapshot recorded at or before that time, even
between averaged chart points. In Settings, **Estimated RAM** shows the approximate
snapshot storage for the selected range, based on recently compressed blocks on
the computers being measured. The estimate appears after 21 recorded samples and includes an
allowance for the open block and the time index. Live charts use additional memory.

Choosing Off clears retained snapshots, returns to the live view, and stops
recording new snapshots. Charts continue to show the latest five minutes of live readings.
Turning history back on starts a new history from that point.

The past is only ever in memory. It is never written to disk and ends with the app;
samples taken while sampling is paused do not exist.

## Configuration

In **Settings**, choose **System**, **Light**, or **Dark** under **Theme**.
System follows the computer’s appearance and is the default. The choice takes effect
immediately and is saved in `settings.json`, whose path is under the title of
**Settings**. Tooltips use the active theme’s popover background and text colors.
**Charts** chooses **Lines**, **3 px bars** or **5 px bars** (see
Charts). Lines are the default.

Configuration files are in `syswatch` in `$XDG_CONFIG_HOME`, which is `~/.config`
unless set to an absolute path, on Linux and on macOS alike:

| File | Holds |
| :--- | :--- |
| `~/.config/syswatch/settings.json` | The settings |
| `~/.config/syswatch/hosts.json` | Saved hosts; never a password or passphrase |

Both are written only when you change something in the app, and are readable only by
you. A file that cannot be read is never written over. History intervals in
`settings.json` are rounded to the nearest offered choice.

```json
{
  "history": {
    "every_secs": 5,
    "keep_secs": 7200
  }
}
```

## Process tree

Rows run repository → checkout → tool → helpers and PIDs. Checkouts that share a folder
are in a row of it, such as `~/.worktrees/project`, unless all they share is the home
directory or the root. A known working
directory outside Git gets its own row; processes without one group by
application. The filesystem root is not a location. The app and
`syswatch procs tree` show the same tree; the command expands all of it.

In the app, click a chevron or double-click a row to open or close it. The
command branches every row with gray `├─` and `└─`. Project, directory and
container rows stay expandable with a single PID; application and helper rows
with one PID become that process.

In the live process list, a row briefly warms red when processes in it start
and cools blue when they exit, even when the branch is closed. One process adds
a faint tint, five together reach full strength, and close bursts of the same
kind build on each other. The background fades over five seconds.

The Processes panel hides system processes by default. Use the filter button
beside search to show them with their `[system]` badges. The filter applies to
search results and the process counts in this panel.

### Workload annotations

A launcher can give a running job a title and an optional project name. The
project tree shows project → run → tools and PIDs. Separate runs keep their own
rows even when their titles match. Run details show the run ID and process
details still show the working directory. Docker membership takes precedence.
Annotations work on Linux locally and over SSH, and on macOS locally and over
SSH with a SysWatch helper that supports them.

On the machine running the job, write a UTF-8 JSON file to
`~/.cache/syswatch/workloads/<id>.json` under the monitored account. Use a
directory owned by that account and writable only by its owner. Write a regular
file with mode `0600` and atomically rename it into place. SysWatch examines up
to 256 entries per scan, each at most 4 KiB. Remove the file when the run ends.

```json
{"version":1,"id":"copper-123","title":"Integration","project":"Copper","pid":1234,"start":5678,"boot_id":"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"}
```

- Use a unique ID per run. Use 1–80 ASCII letters, digits, underscores or hyphens.
  The filename must match the ID.
- Use a title and, optionally, a project name of up to 160 UTF-8 bytes each.
- Use the PID and start time of a live process under the monitored account.
  On Linux, set `start` to field 22 of `/proc/<pid>/stat` and `boot_id` to
  `/proc/sys/kernel/random/boot_id` without its newline. On macOS, use the
  process's Unix start time in microseconds from `PROC_PIDTBSDINFO` and omit
  `boot_id`.
- Omit `cgroup` to include the anchor and its same-account descendants. On
  Linux cgroup v2, an optional `cgroup` names the absolute path of the run's
  dedicated cgroup. The anchor must be in that cgroup or a subgroup. In that
  case, all same-account members of the cgroup and its subgroups appear in the run.

SysWatch verifies the anchor in each process sample. Stale or invalid
annotations leave processes in their ordinary groups.

### Columns

- **# procs** in the app and **Processes** in the command count the processes in each
  row, including collapsed branches. The command also has the **PID** of single ones,
  which the app tells in their details.
- **Age**, in the app, is how long the oldest process of the row has run, in its largest
  unit: `47s`, `5m`, `3h`, `2d`. It is blank where the system does not tell.
- **CPU** is a whole-machine percentage: one busy core of eight is 13%. It is
  amber from 30% and red from 70%.
- **Memory** is resident memory summed over the row, gray below 1 GB (1024³ bytes).
  Units advance by 1024, through EB.
- **Network** and **Disk**, in the app, show each row's combined transfer rate (download plus upload, or read plus write), gray below 1 KB/s, beside a two-colour mirrored line matching the Overview cards (download/read above, upload/write below). Clicking either header sorts every level by that rate without changing default CPU/memory tiers; exact per-direction numbers appear in details.
- The lines beside CPU and memory are the past of every row, open or not, over the same
  time as [charts](#charts) and on a square-root scale of the machine. Idle rows and memory under 1 GB draw them in gray.
  As a window narrows, bandwidth lines hide first, then CPU and memory lines, then bandwidth values so names stay readable.

Point at the (i) beside any app column heading for its explanation. Thin vertical
lines separate the measurements and continue through section headings. **Name** and
**# procs** share one section. CPU and memory values are right-aligned in their
cells. When charts are visible, their headings align with the right ends of
their charts, and the memory value cell fits nine characters.

Labels are light gray below 10% CPU, normal from 10% and red from 30%. Container IDs,
`(deleted)` and `[system]` stay gray. `(deleted)` means the running executable
was removed or replaced on disk.

Process CPU and memory refresh about every three seconds and CPU covers that
whole interval. Aggregate readings refresh every second.

### Order

Tools sort before system-only groups, then by tier: how much of the machine a row
takes, which is the larger of its average CPU over the last minute and its share of the
memory now.

| Tier | From | Leaves under |
| :--- | :--- | :--- |
| Heavy | 30% | 18% |
| Busy | 10% | 6% |
| Light | 2% | 1.2% |
| Idle | | |

A row also leaves a tier that it last reached five minutes ago. CPU over the edge of
Busy or Heavy in three looks in a row, nine seconds, puts a row there at once and keeps
it there for a minute. What is under an open row ranks the same way. Disk and network
do not count, as there is no share of them to take. Colours tell the CPU of now, so a
red name in a low tier just started, and a gray one in a high tier has memory or has
just finished.

Within a tier repositories come first; rows then sort by name, with `~` paths first.
The selection follows its process: into a group when a singleton becomes one, or to a
nearby row when it exits. While the pointer is over the list, or a row's menu is open,
rows keep their tiers; what they use is still that of now.

In the app a header marks where each tier begins, and `System`. Hover over a tier
name to see its thresholds and how they relate to the latest CPU reading. A fainter one titled
`Folders and apps` parts them from the repositories of the same tier. The header of the
group scrolled to stays over the rows, and the rows of the group under the pointer light
up together. In All Hosts a row has the highest of its hosts' tiers. A moment of the past
ranks by the minute before it. The command has no past to go by, and ranks by the second
it measures.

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

Outside repositories processes group by folder. Folders under one folder of the home
directory, or of the root, share a row, named after the deepest folder that holds them
all, and nest in it as they do on disk. The home directory itself has a row of its own,
and the root is no location. `(deleted)` marks a folder that was removed while processes
work in it, such as a worktree; without it there is nothing to tell its repository by.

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
Host cgroups and Docker's `moby` containerd shims establish which processes belong
to each container. When a new container appears, SysWatch can read its assigned name,
image and Compose project and service with the host's Docker CLI and local Unix socket.
When connected over SSH without the SysWatch helper, this lookup also uses the host's
`timeout` command if available.
The tree shows the name beside the short ID. On a phone, the short ID sits below
the name so both have room. Without a name, the tree shows a recognizable
workload when the processes agree on one, or just the short ID. Select the container
to see its image and Compose details when available. A name stays cached until another
container is discovered or monitoring restarts. Docker's daemon, CLI and proxies share
the Docker group. Unrelated containerd workloads keep their own groups.
Containers inside a virtual machine are not visible
as host processes.

### Finding

`/`, `Ctrl`/`Cmd`+`F`, the magnifier of the process list or Find Processes in the View
menu opens a field. Search results list individual processes from every branch, including
closed ones, also on All Hosts. From a view without a list it leads to Processes.

Rows are found as fzf finds lines: by letters in their order, whatever is between them.
Every word has to match, in any order, in the row's name or in one that it is in:
`store bun` finds `bun` in `acme/storefront`. Capital letters match only themselves.

| Word | Matches |
| :--- | :--- |
| `word` | Its letters, in their order |
| `'word` | As it is written |
| `^word`, `word$` | At the start, at the end |
| `!word` | Not there, nor in what the row is in |

The best come first: rows whose own names match, then those that are in what matches,
then those whose command has every word as it is written. A process is found by its PID
too, which is then beside its name. Each result shows the process's tree location and
highlights matching characters with a solid background. Where space is tight, unmatched
context is left out first. Details, the menu, and choosing several rows work as they do in
the tree.

`↑` and `↓`, `Ctrl`+`P` and `N` or `K` and `J` select, also with `Shift` for several, and
`PgUp` and `PgDn` by a screenful. `Enter` shows the row in the tree, with what it is in
open. `Esc` shows all rows again, and what was selected before.

### Sorting

Press **CPU** or **Memory** over a list to have the rows that use the most first, at every
depth and without sections, or **Age** to have the oldest first. In All Hosts press a
host's name for what it uses. Another
press, or one on **Name**, brings the default order back. Rows move as what they use
changes, except while the pointer is over the list, and rows that tell the same share of
the CPU keep the default order among them. What is [found](#finding) is sorted too. The
order is kept in the settings, one for the lists of single hosts and one for All Hosts.

### Details

Details start open beside the list, or below it in a narrow window. Press `Esc` to hide
them and give the space back to the list. The process list toolbar has a button to
show or hide them on any view with a process list. Escape closes the finder or returns
to the live sample first when either applies.

Drag the edge between a list and the details beside it to change how wide they are.
All lists keep that width, also the next time the app runs. Details tell what the
selected row is and uses. What is shown stays where it is as use changes.

- **Every row**: its name, cut at its start where it does not fit; what sort of thing it
  is, with an (i) that says what that means; its CPU and memory, with lines of their
  past.
- **Rows with rows in them**: the same tree as the list's, of that row alone, with what
  repeats folded. Inside starts at the panel's content edge. A flat list of processes
  uses the space otherwise reserved for expand arrows. Point at a row in it for its
  lines, path and facts, and at the (i) for the row's own, among them how old its
  oldest and its newest process are. Each row of
  the tree tells its age too, unless the details are too narrow. Double-click one to go on from there: it is selected in the list, and an
  arrow before its name leads back. A program also has the command of the process that
  started all others of it, if one did.
  - Programs that each started only the next are one row, `just › +2 › cargo`, with what
    all of them use. Point at it for the PID of each and what it uses itself. `+2`, or the
    arrows where all names fit, show them one by one, and the arrows fold them again. One
    that uses 10% of the CPU by itself is named where there is room, and the last always.
  - Processes that are all a program has, with its name, are one closed row, `rustc ×4`.
  - Repositories, checkouts, folders, containers and computers never fold, and the list
    never folds anything.
- **A process**: its whole command, with a button that copies it; its PID, parent, owning tool and user; its state, GPU, disk activity and
  threads; peak, swapped and reserved memory; how long it has run; its repository,
  container, folder and program. Parent User is the account of the parent process in the
  sample. Paths use one line and shorten at the start where space is limited. Point at
  a path for a button that copies it whole. Selecting a local Claude Code, Codex
  or Antigravity process shows the live sessions associated with its PID, including
  their names and states where available. An application group shows sessions
  matched to its member processes. Antigravity infers ownership from the
  workspace and recent activity. Codex can infer ownership from the workspace
  and timing when the session cannot be matched directly. Where nothing ties a
  session to its process, likely sessions are listed after the matched ones, marked
  **Guessed** with when they were last active and an (i) that tells why they may have
  ended: a Codex app server shows the threads it logged work on since it started, and
  a Claude Code session shows its subagents whose transcripts were written in the last
  30 minutes without a final answer, which an interrupted subagent shares. Point at a
  session ID to copy it. The desktop package includes the lookup helper. For a source build,
  `just gui build` puts both binaries in `bin/` and requires Go.
- **Several rows**: the same for all of them, each process counted once though one row
  holds another.
- **All Hosts**: a row on several hosts has a row for each, which opens to that host's
  own tree; the CPU of the busiest, the memory of all, and lines of each host in both.

## Command

`syswatch procs tree` measures CPU for `--interval` milliseconds (100–5000,
default 1000) and prints every row. The human summary counts top-level groups and PIDs.
`AGENT=1` prints one bullet per row. See the
[agent skill](../skills/syswatch/SKILL.md) for its format. Human output uses Nerd
Font icons and is coloured on a terminal unless `NO_COLOR` is set.

## Platforms

macOS and Linux. Text from processes, files and devices is stripped of control
and bidirectional characters before display. Missing readings are left out or
shown as `--`; SysWatch never estimates them.

macOS keeps the CPU and memory of other users' processes, such as root's
`fseventsd` or `WindowServer`, from programs without privileges. SysWatch reads
them from `ps`, which the system installs with them. `kernel_task` is not listed by
`ps`, so the time the kernel spends is in the CPU chart but in no process row, and
the working folders, commands and disk traffic of those processes are unknown.

**Processes of other users** in the settings asks for an administrator's password
to start `syswatch-reader`, which comes with the app, as root. **Install helper**
installs it as a launchd daemon at
`/Library/PrivilegedHelperTools/com.alexgorbatchev.syswatch.reader`, so it runs from
then on; **Allow until SysWatch quits** starts it for this session only. Either way
it reads every process, `kernel_task` included, with its folder, command and disk
traffic, changes nothing, and answers only the person who started it, on a socket
in `/var/run`. SysWatch and `syswatch procs tree` ask the installed helper first,
then one started for the session, then `ps`. Once it is installed, the settings offer
**Reinstall helper**, which puts in the copy that comes with this app, and
**Remove helper**, which stops and deletes it. The installed copy belongs to root.
After each of these the settings tell whether it worked, until they are opened again;
closing the password dialog changes nothing and tells nothing.

## Architecture

- `crates/core` samples the machine, groups processes and builds presentation
  models with semantic tones. It has no UI dependency. Its `remote` module measures
  other machines over SSH, with their own commands or with a copy of the CLI.
- `crates/gui` draws those models with GPUI. A collector thread hands over the
  newest sample; an unread one is replaced.
- `crates/cli` prints them, and serves them to the app on another computer.
