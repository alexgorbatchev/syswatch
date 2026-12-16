---
name: syswatch
description: Use when finding which projects, tools, containers or processes are using a computer's CPU or memory with the syswatch CLI.
author: alexgorbatchev
metadata:
  created_on: 2026-11-28 13:40
  last_modified: 2026-12-16 08:02
  status: current
---

Set `AGENT=1` (also `true` or `yes`) for compact output, for example
`AGENT=1 syswatch procs tree | grep -E '^- '` for the top-level rows.

`syswatch` reads local process, repository, container and workload metadata. Only `syswatch serve` and
`syswatch phone` act. Every command accepts `-h, --help` (bool, default false); the root also accepts
`-V, --version` (bool, default false). `syswatch procs` only groups `procs tree`. Generated commands:
`syswatch help`, `syswatch completion <shell>`, `syswatch skill` (prints how to install this skill,
offline) and `syswatch skill install <dir>` (installs into `<dir>/syswatch` with Git, prints
`installed: <path>`, refuses an existing destination).

## syswatch procs tree

Prints the process tree with every branch expanded, after measuring CPU use for the interval.

- `--interval` (uint64, default: 1000): measuring time in milliseconds, from 100 to 5000. Longer intervals smooth out bursts.

Agent output starts with one machine line, then one bullet per row indented one space per level:

```text
host:box groups:66 pids:339 cpu:43.7% mem:34.9GB/124.9GB
- owner/repo procs:9 cpu:21% mem:678.9MB
 - ~/work/repo procs:9 cpu:21% mem:678.9MB
  - zed procs:2 cpu:20% mem:512.0MB
   - zed pid:4242 cpu:18% mem:400.0MB
```

- Levels run repository or directory, checkout or folder in it, tool, helper, process. Checkouts of a repository that share a folder below the home directory or root nest in a row of that folder, labelled by the rest of their path; directories outside repositories that share a top-level folder of the home directory or root do the same. `Docker` groups containers, then their processes. Container labels pair the Docker name with the short ID, or show a recognizable workload and the ID, or the ID alone, when the name is unavailable (the lookup uses the monitored Linux host's Docker CLI and local socket). Programs without a known working directory group by application.
- A verified launcher annotation, read from the monitored account, groups a job under its title and optional project name; simultaneous runs get separate rows. Docker membership takes precedence.
- `cpu` is a share of the whole machine, so one busy core of 32 is 3%; `n/a` means the core count is unknown. `mem` is resident memory in 1024-based units, summed over the row.
- `procs` appears when a row holds more than one process; `pid` on rows that are a single process.
- `[system]` marks rows made only of operating system helpers. `(deleted)` marks a program whose executable, or a directory it uses, was replaced or removed.
- Top-level rows list tools before system rows, then by the larger of their CPU and memory shares (30% or more, 10–30%, 2–10%, less), repositories first within these, then by name.

## syswatch serve

The far end of the desktop app's SSH connection; the app starts it. It writes one JSON object per line to stdout, starting with `{"hello":{"version":"..."}}` and followed by a `sample` per interval, reads one request per line from stdin, and exits when stdin ends. It opens no port. On Linux, `sample.containers` maps verified full container IDs to name, image, Compose project and Compose service, and `sample.power.thermal_zones` omits zones with unreadable or invalid temperatures.

Requests are `{"pause":true}`, `{"pause":false}` and `{"signal":{"signal":"terminate","targets":[{"pid":1234,"start":{"secs_since_epoch":1764000000,"nanos_since_epoch":0},"name":"zed"}]}}`, where `signal` is `terminate` (SIGTERM), `kill` (SIGKILL), `interrupt` (SIGINT), `hang_up` (SIGHUP), `quit` (SIGQUIT), `abort` (SIGABRT), `pause` (SIGSTOP), `resume` (SIGCONT), `user1` (SIGUSR1) or `user2` (SIGUSR2). It signals only processes whose start time still matches, with the permissions of the user running it, and answers `{"signalled":{...}}` with each refusal and why. Terminate refuses a live target without a recorded start time.

- `--interval` (uint64, default: 1000): how often to measure, in milliseconds, from 100 to 5000.
- `--protocol` (uint32, default: any): the protocol the app speaks; anything but this program's own, `2`, is an invalid argument.
- `--check` (bool, default: false): start nothing; exit `0` when the protocol is spoken.

## syswatch phone

Pairs the SysWatch phone app with this computer where no desktop app runs. It listens on TCP port 7227, or another free port it prints, and announces itself on the local network until a phone that was told the code takes this computer and the hosts the desktop app saved here. A code serves one phone; after three wrong tries there is another. The phone gets how to reach each host and its known keys, never a password or private key; this computer is offered as the current user at its address and SSH port, known by `/etc/ssh/ssh_host_*_key.pub`. Hosts reached through a proxy command are left out.

It then asks on stdin whether the phone may sign in; only `y` or `yes` agrees, and no answer is no. Agreeing adds the phone's key to `~/.ssh/authorized_keys` here, on each host handed over and on hosts that lead there, restricted to running commands. A host that would ask for a password counts as refused. It exits `1` when any host did not take the key.

- `--address` (string, default: this computer's own network address): the name or address the phone reaches this computer at, such as a VPN name. It fails without one.
- `--ssh-port` (uint16, default: 22): the port of this computer's SSH server.
- `--let-in` (bool, default: false): let the phone sign in without asking.

Agent output:

```text
computer:box at:10.0.0.2 code:123456
left-out:web why:It is reached through a proxy command
wrong-code
code:654321
taken:Pixel 7 hosts:2
ask:let-in y/N
let-in:box added
let-in:db failed why:Permission denied (publickey).
```

`at` carries `:<port>` when the port is not 7227. `code` repeats after three wrong tries. `ask` appears only without `--let-in`; `let-in:none` follows a refusal. Each host is `added`, `known` when it could sign in before, or `failed`.

## Exit status

`0` success, including when the reader closes the pipe early; `1` output or other failure, printed to stderr as `ERR: <message>`; `2` invalid arguments.

## Contributing fixes

When you verify a bug in this tool or a mismatch between this skill and the tool, fix it in
<https://github.com/alexgorbatchev/syswatch> with a regression test that fails without the fix, and open a
pull request. Use a minimal sanitized reproduction; keep raw logs, transcripts, credentials, private
endpoints and caller data out of the pull request.
