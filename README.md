`syswatch` shows which projects and tools are using your computer. It is a desktop resource monitor for macOS and Linux that groups processes by repository, with a command that prints the same process tree for people and agents.

![The overview: CPU, memory, network and disk over the processes by project](docs/images/overview.png)

# What It Does

- **One window**: CPU, memory, network, disks and processes share an overview, and each has a page of its own.
- **Projects, not PIDs**: Processes group by repository, checkout, tool and helper, so a build and everything it spawned read as one row. Each row has the lines of its CPU and memory.
- **Containers stay together**: Docker containers and their processes form their own group.
- **Whole-machine numbers**: CPU percentages are shares of the machine, so rows compare directly.
- **The last hour**: Press a chart to see the whole window as it was at that moment, processes included.
- **All hosts at once**: One view has a tile for every computer and the work of them all, so a repository building on three of them is one row.
- **Other computers**: The same views show any Linux or Mac you reach over SSH, from your SSH config or from details you type.
- **Scriptable**: `syswatch procs tree` prints the fully expanded tree, compactly when `AGENT=1`.
- **Careful**: It needs no elevated privileges; on macOS an optional helper reads the processes of other users in full. Terminate sends SIGTERM immediately, and the other signals ask first.

![The process list with a repository's checkouts opened, and the details of one](docs/images/processes-light.png)

![A folder's menu, with what each signal means](docs/images/kill-tooltip.png)

![All hosts: a tile for each computer over the work of them all](docs/images/all-hosts-wide.png)

# How It Works

- The app samples the machine every second and draws the newest sample at the right edge of every chart. It follows the system's light or dark appearance.
- Each process belongs to the repository its working directory is in. A helper working in another project counts toward that project.
- Select a row to see its owners, executables, working directory, owning tool and command. Expand it to see what it is made of.
- Press `/` to find rows by some of their letters, as fzf does, however deep they are. `Enter` shows one in the tree.
- Right-click a row to expand it, copy what is known about it, open its folder or end its processes.
- Pick a computer in the toolbar. Connecting uses your system's `ssh`, with its keys, agent and settings, and asks for passwords in the app.
- Pick a view in the toolbar, press a card, or press `1`–`6`, and `0` for all hosts. `p` pauses and `?` lists every shortcut.
- Point at a chart to read its values. Press it to look back to that moment, step with `[` and `]`, and return with `Esc`.
- The command measures CPU use for a second, prints the tree and exits.

# How it Really Works

- Repositories are identified from the local `origin` remote without contacting it. Repositories without a network remote combine by directory name, with a row for each checkout, nested in the folders that several share.
- Chart statistics cover exactly what is visible: a peak that has scrolled off is not reported. Time labels come from measured sample times.
- Process CPU and memory refresh every three seconds, aggregate readings every second, so the two can differ within a frame.
- Processes without a known working directory group by application. `[system]` marks groups made only of operating system helpers, which sort last.
- Rows sort by how much they took of the CPU over the last minute or of the memory, in four tiers, then repositories first, then name. Colour tells the CPU of now. Nothing moves under the pointer.
- Reading other users' processes depends on your permissions. Missing details stay blank rather than estimated.
- Hosts need nothing installed: the commands they already have measure them, over the one SSH connection. For temperatures, fans and power, and full detail on a Mac, the app can install its own copy in `~/.cache/syswatch` there, and keeps it the same as the app.
- The past is kept in memory alone and never written to disk. The settings choose how much of it, and estimate the memory that takes.
- With the overview open and no input, a Linux release build measured **2.9% of one CPU core** and **287 MB (274 MiB) peak resident RAM**. The [measurement](scripts/profile/measure.py) used default settings under Xvfb and sampled for 40 seconds after a 60-second warm-up. The graphics driver, number of processes and amount of retained history affect the result. Run `just idle-memory` to check the 100 MB gate.
- Configuration is in `~/.config/syswatch`, or `$XDG_CONFIG_HOME/syswatch`, on every platform: `settings.json` and `hosts.json`. Passwords and passphrases are never saved.
- `syswatch` writes results to stdout and errors to stderr. It exits `0` on success, `1` on failure and `2` on invalid arguments.

# Installation

Download the desktop app (`syswatch-app-*`) or the `syswatch` command for your platform from the [latest release](https://github.com/alexgorbatchev/syswatch/releases/latest). `SHA256SUMS` covers every archive.

Install the app on macOS. The bundle is not notarized, so the last line lets macOS open it:

```sh
tar xzf syswatch-app-macos-aarch64-X.X.X.tar.gz -C /Applications
xattr -dr com.apple.quarantine /Applications/SysWatch.app
```

Install the app on Linux, with its launcher entry. It needs a Vulkan driver, `libxkbcommon` and `libxkbcommon-x11`:

```sh
tar xzf syswatch-app-linux-x86_64-X.X.X.tar.gz -C ~/.local --strip-components=1
```

Install the command:

```sh
curl -LO https://github.com/alexgorbatchev/syswatch/releases/download/vX.X.X/syswatch-macos-aarch64-X.X.X.tar.gz
tar xzf syswatch-macos-aarch64-X.X.X.tar.gz
```

# Quick Start

Show every project, tool and process:

```sh
syswatch procs tree
```

Sample Output:

```text
box  3 groups · 5 PIDs · cpu 43.7% · mem 34.0 GB / 124.0 GB

APPLICATION / PROJECT  PROCS  PID  CPU       MEM
 owner/repo               3       37%    1.5 GB
└─  ~/work/repo           3       37%    1.5 GB
   └─  zed                3       37%    1.5 GB
      ├─  zed             1    10  20%  512.0 MB
      └─  rust-analyzer   2       17%    1.0 GB
```

Show projects only, for an agent:

```sh
AGENT=1 syswatch procs tree | grep -E '^- '
```

# Options & Flags

`syswatch`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--help` | `-h` | | Show help for any command |
| `--version` | `-V` | | Show the version |

`syswatch procs tree`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--interval <MS>` | | `1000` | How long to measure CPU use, from 100 to 5000 milliseconds |

`syswatch serve` is what the app runs on a host; you do not need to run it.

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--interval <MS>` | | `1000` | How often to measure, from 100 to 5000 milliseconds |
| `--protocol <VERSION>` | | | The protocol the app speaks; any other than its own is refused |
| `--check` | | | Only tell whether the protocol is spoken |

`syswatch skill` prints how to install the agent skill, and `syswatch skill install <dir>` installs it.

Set `AGENT=1` for compact output, and `NO_COLOR` for uncoloured terminal output. Human output and the app use [Nerd Font](https://www.nerdfonts.com/) icons; the app bundles its font.

# License

[MIT License](LICENSE), copyright 2026 Matt Hartley.
