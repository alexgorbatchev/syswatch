---
created_on: 2026-10-14 16:39
last_modified: 2026-12-24 07:05
status: current
---

# Syswatch fork

This fork is Alex's personal resource monitor, evolving into an application
shaped around his workflow. Prioritize his explicit product decisions over
preserving upstream presentation or feature parity. The overview is the primary
design target: understand which projects and tools consume resources, including helpers.

SysWatch is a GPUI desktop app with a companion CLI. The app shows other machines
over SSH, with their own commands or with a copy of the CLI.

## Commands

- Prepare dependencies: `just setup`.
- Launch the app: `just run`.
- Run the CLI: `just cli procs tree`; in agent mode: `just cli-ai procs tree`.
- Test one crate: `just core test [name]`, `just terminal test [name]` (the CLI),
  `just gui test [name]`. Affected crates: `just test-affected [base]`.
- Full validation: `just check`, which includes the profiling gate, `just profile`.
  Coverage gate: `just coverage`.
- Find where idle CPU goes, on Linux: read `scripts/profile/AGENTS.md` first.
- Render the app's states to PNG without a display using `gpui-screenshots`, of a made-up computer:
  `just gui screenshots capture <directory> [state ...]` (`list` prints states,
  `live <state>` opens a window); `just snaps` renews those in the README,
  where each `docs/images/<state>.png` names the state it shows.
  `just gui screenshots-live capture <directory> [state ...]` shows this computer,
  for nobody else to see.
- The phone app and pairing: `just mobile test [name]`; its screens of made-up hosts:
  `just mobile screenshots capture <directory> [screen ...]` (`list` prints screens,
  `live <screen>` opens a window);
  the Android package:
  `just mobile package [release|profiling] [target ...]`, `x86_64-linux-android` for an
  emulator. Debug builds crash in emulators.
  Never uninstall the app from a phone to get past another signer: that deletes its hosts and key.
- Renew the pictures of the interface glossary, which needs Node and ffmpeg:
  `just glossary [code ...]`; check it without rendering: `just glossary-check`.
- Build into `bin/`: `just build`. Package the app into `dist/`:
  `just gui package [target]`; `scripts/smoke-app.sh` launches a package.
- Releases are built, signed and uploaded from an Apple Silicon Mac, Linux through
  Docker: `just release-build`, `just release-sign`, `just release-upload <notes>`,
  as `docs/RELEASING.md` describes. GitHub Actions only runs CI.
  Every release holds the phone app's package and `update.json`, or installed ones find no updates.
- On Linux run GUI cargo commands through `just`: its recipes find libraries
  whose `-dev` packages are not installed.

## Layout

- `crates/core`: sampling, grouping and presentation models, `remote/` for other
  machines, `recording.rs` for the past, `config.rs` for configuration files and
  `signal.rs` for signalling processes. No UI dependency.
- `crates/gui`: the app. `components/` holds reusable drawing pieces, `window/`
  the views, `theme.rs` every colour, `layout.rs` shared sizes, `command.rs` every
  key and menu.
- `crates/reader`: `syswatch-reader`, which reads every process of a Mac as root
  for the person who started it, installed or for one session. It only reads.
- `crates/pairing`: how the phone app takes hosts from the desktop app.
- `crates/mobile`: the phone app, on `crates/gui`'s pieces. Only `android.rs` and `android/`
  know the platform, so its screens are tested on a computer.
- `crates/profile`: what the app costs while idle, and the budgets it is held to.
- `scripts/profile`: tools that measure the running app and tell where its time goes.
- `crates/cli`: the `syswatch` command, on `cli-command-kit`.
- `skills/syswatch/SKILL.md`: the CLI's agent skill.
- `glossary`: names and pictures of the parts of both apps. `site/entries.js` holds the
  entries and `captures.mjs` the scene and the box that each picture shows.

## Product intent

- The prime objective: keep the CPU, memory and other resources that the app and the
  programs it starts use in regular operation as low as possible; it outranks every
  other goal here. Ask Alex before any change that may raise them, with measured
  numbers: memory growth of 5 MB or more, or any lasting rise in CPU. A few kilobytes
  need no question.
- Keep the app looking and behaving like a native desktop app: panel surfaces,
  pointer controls for everything keys do, smooth charts, and colours that follow
  the system's light or dark appearance. Never reproduce a terminal: no character
  grid, box-drawn frames, key hints in place of controls or dotted graphs.
- Draw the large charts, those of cards, pages and host tiles, as smooth lines unless
  Settings chose tiny bars of 3 or 5 px. Bars are a way of drawing alone: the history, the
  axis, readouts and picking a moment stay as they are. Draw a bar for every equal stretch
  of time represented by its pitch, from multiples of its length so finished ones keep
  their height on a fixed axis, as high as the highest reading of its stretch. The newest
  shows the latest reading, with the highest it reached held as a cap. Snap bar width
  and a shared 1 px gap once per chart to device pixels, with the newest bar at the
  right edge. Move the pointer guide freely along the time axis and put its dot at the
  tip of each solid bar it crosses. Round the end of a bar that it grows to with a 1 px
  corner: its top on a chart that grows up, and the top of the upper half and the bottom
  of the lower half on a mirrored one. The CPU and memory cards in process details use the selected
  3 or 5 px width on the row history's existing axis. Process rows and small core
  charts use evenly spaced 1 px bars in either bar mode. All use smooth lines in
  line mode.
- Show every subsystem and the shared project/application tree on the overview,
  with the process list as its main work area, and each subsystem on a page.
- Print the same process tree, fully expanded, from `syswatch procs tree` for
  people and for agents (`AGENT=1`).
- Keep repository → checkout/worktree → tool → helpers/PIDs as distinct rows.
  Never flatten a repository and process into a combined label or remove the
  project/folder hierarchy merely because it contains one PID.
- Group each PID by its own working directory. Within Git, group directories by
  checkout/worktree root beneath the repository; outside Git, use the known
  working directory, nested by folder under the one at the top of the home
  directory or root. The filesystem root is not a location: processes there
  group by application. A helper in another project belongs to its own project.
- Nest a repository's checkouts by the folders their paths share, never by the home
  directory or the root alone.
- Combine local repositories without a network origin by repository directory
  name, preserving each checkout path as a separate child row. Keep remote
  repositories identified by host and repository.
- Use parent relationships to attribute helpers to their owning tool within
  these location boundaries. Keep the owning tool available in process details.
- Docker is an explicit exception: Docker → containers → PIDs takes precedence
  over directory/project grouping. Use verified container membership; never
  assume every `containerd` process belongs to Docker.
- Without a known location, combine matching applications across OS users and
  installed versions. Show owners and executable paths in details. Runtime names
  and versioned launchers should resolve to the actual tool where evidence
  supports it; do not infer ownership from arbitrary command-line substrings.
- Collapse application/helper groups containing one PID into a process row.
  Preserve repository, folder, and container navigation rows.
- Sort tools before system-only groups, then by `Tier` (`crates/core/src/tiers.rs`): the
  larger of a row's average CPU over the last minute and its memory share, with edges
  that rows do not flip over and quick promotion of new hogs. Colour alone tells current
  CPU. Rows keep their order while the pointer is over the list or a menu is open.
  Within each tier, put all repositories first and sort them alphabetically,
  including local repositories and repositories hosted outside GitHub.
  Sort remaining rows by name, with `~` paths before other names.
  Preserve selection and expansion as rows move.
- Sort rows by the CPU, memory or age they tell when a column's title is pressed, at every depth
  and without these groups, and back by the default order with another press or **Name**.
  Keep it in the settings. `crates/core/src/order.rs` holds every order.
- Mark where these groups begin with a header, its small title over the names after a
  bit of line, fainter within a tier, with space around it. Hold the header of the group
  scrolled to over the rows. Light up all rows of the group under the
  pointer, not its header, with a transition. Derive groups from the `Rank` that sorts rows.
- "System" means OS/session infrastructure such as systemd, sshd, ssh-agent,
  gpg-agent, and D-Bus. PostgreSQL, Redis, Docker, VMs, and development tools stay
  with tools regardless of root ownership or OS installation paths.
- Show whole-machine CPU percentages without `.0`, resident memory, and a line of both
  for every row at every depth, in the list and the details. Match the CPU view's warning/critical colors. Memory below 1 GB is
  gray, using the app's 1024-based units.
- Color the app's first-column labels by each row's whole-machine CPU: light
  gray below 10%, clearly brighter than other gray text, normal foreground (white on
  dark themes) from 10% to below 30%,
  and red from 30%. Group labels use aggregate CPU; PID labels use their own.
  Render container IDs and `[system]` badges in gray at every CPU level.
  Preserve contrast on selected rows.
- Cut labels and paths at their start, on one line, and keep every scrollbar clear of
  what it scrolls.
- Give details of every row the same heading: name, kind and an (i) that explains the
  kind. Nothing in them comes and goes as use changes. Show a row's own tree, with paths
  and facts in the tooltips of its rows, but never a command, which cannot be copied there:
  the details have it with a button. Double-clicking a row of that tree drills down to it. Fold it by its shape alone
  (`crates/core/src/folds.rs`): programs that only started the next, and workers of one
  program. Never fold the list, places, containers or computers.
- Find individual processes as fzf finds lines (`crates/core/src/finder.rs`): flat, best
  first, names before places before commands. Give each result its tree location and
  highlight matched characters with a solid background. Opening the finder moves nothing,
  `Enter` shows the process in the tree and `Esc` goes back to what was selected.
- Open details of the selected rows beside the list by default, or under it in
  narrow windows, with the first row initially selected. Escape hides the details and
  their edge, giving the space back to the list. The list toolbar toggles the details.
  Their width is dragged, shared by all lists, and kept in the settings.
- Signal processes from the Kill submenu, which is first in a row's menu, for one row or several, on
  every host a row is on. Send Terminate immediately. For other signals, confirm how
  many processes are targeted, where they are, and what the signal does.
- Keep Terminate progress on the process row and on collapsed groups. When it
  fails, identify the process and the reason in the info icon's tooltip.
- Keep paths in process details to one line and copy the full path. Show the
  parent process's account when the snapshot identifies it.
- Look up live Claude Code, Codex and Antigravity sessions when a local process
  is selected. Match the PID and start time and keep discovery out of idle sampling.
- Show the age of every row, that of its oldest process, in the list and in the details'
  tree, and take its width from names, never from a host's column.
- Show every row's process count, also of one. In the app, put **# procs** beside
  **Name** without a divider. Run the other vertical column dividers through section
  headers and leave space between them and the charts to their left. Where charts fit,
  align metric headings with their charts' right edges and right-align values in
  their cells. Reserve nine characters for the charted memory reading, as in
  `999.99 XX`. Give each heading an (i) tooltip explaining what the column shows.
  Never cut a host's name in a column header. The app shows PIDs in
  details and when the finder matches a PID. The command shows PIDs on leaves, in a
  column after the count.
- Use the same repository icon, Nerd Font `e725`, for every repository.

## Implementation and verification

- Read applicable skills and inspect source, dependencies, and repository state
  before editing. Ground implementation and completion claims in tool evidence.
- Use `crates/core/src/process_tree.rs` and its modules for grouping, ranking,
  ownership and stable row identities. Build every frontend's rows through
  `ProcessTable` in `crates/core/src/procs.rs`, and every panel's data in
  `crates/core/src/panels.rs`. Frontends lay out, color and print; they never
  group, total or derive a statistic.
- Carry emphasis as `Tone` and resolve it to colors in the frontend.
- Keep grouping snapshot-based so it depends only on the displayed sample.
- Sample only what a frontend shows: request it through `Probes`.
- Keep the past in memory, within what the settings allow; never write it to disk.
  Views read `Monitor::shown`, so that each of them shows the past too. Keep each
  block independently decodable and estimate snapshot memory from measured block sizes.
- Keep every configuration file in `config::directory()`, the same on each platform.
- Read Linux processes through `crates/core/src/collect/proc_reader.rs`: each
  file once a scan, through a descriptor kept open while they last, and a kernel
  thread no further than its `stat`. Parse `/proc` text in `collect/procfs.rs`,
  which the shell collector shares. Elsewhere keep process refreshes on their own
  sysinfo `System`: sharing the aggregate CPU instance divides process time by
  the wrong interval.
- Group a sample's processes once: take the `Forest` from the monitor's
  `ForestCache` for its history and its views alike.
- Use Ely (`ely-core`, the component library of t3code-rust) for standard
  components. Put reusable components Ely lacks in `gpui-components`, such as
  the `ColumnTree` that draws the process hierarchy, not in this repository.
- Set text in the bundled Maple Mono Normal NF, as t3code-rust does, and take
  colours from Ely's palettes.
- Keep what the app and the programs it starts do while nobody touches it within the
  budgets in `crates/profile/src/work.rs`, and add work it repeats on its own there. When a
  budget is passed, find what it is spent on with the tools in `scripts/profile`
  before anything else; raise one only for something people see, after Alex agreed. Read
  a Linux process without its threads.
- Pin `gpui-pre` and `gpui-pre-platform` to the exact version Ely requires, and
  `gpui-pre-mobile`, GPUI on Android, to a revision for that version.
- Never require anything on a host. `remote/shell/` measures it with commands any
  POSIX system has, and its tests compare the result with the local collector's;
  installing the CLI only adds detail, and the copy is kept identical to the app's.
- Combine machines only in `crates/core/src/fleet.rs`, on top of each machine's own
  tree. Never add up CPU shares of different machines. Connect without asking unless
  the person asked for that host.
- Show another machine through the same `Snapshot`, so every view works on it.
  Nothing in presentation may read this machine's files, users or environment:
  carry it in the snapshot. Raise `remote::PROTOCOL` with any change that an
  installed helper of the previous version would misread.
- Treat everything a host prints as untrusted: tell the script's own lines by the
  connection's token, and send paths and PIDs back only as data.
- Change a host only when the person asked for that change: install the helper
  after a press and then replace only that copy, add a phone's key after a press, restricted to
  commands, and signal through `signal::send`, which checks start times. Use the same
  confirmation rules on every host.
- On a desktop reach hosts with the system's `ssh` alone, never save a secret, and pass a
  host's details to it only after `Host::problems` accepts them. A phone has no `ssh`: there
  `crates/mobile/src/ssh.rs` carries the same connection, with a key made on the phone
  that never leaves it, and refuses hosts whose key is another than is known.
- The phone app looks for a newer version only when people press the button, never at launch
  or on a schedule: call `check()` of `gpui-mobile-updater`, not `check_every()`.
- Listen for phones only while people have that dialog open, and tell nothing to one that
  has not proved that it knows the code. Never hand over a password or private key.
- Collect process/container metadata read-only. Keep actual OS PIDs and parent
  PIDs intact; display grouping must not fabricate process ancestry.
- Scrub new externally sourced strings in `crates/core/src/collect/sanitize.rs` before
  display, including fields introduced for grouping.
- For executable behavior changes, add or update meaningful behavioral tests and apply the coverage scope and metrics in the `programming` skill. Use red/green tests, then temporarily disable the change
  and confirm the tests fail. Report checks and coverage actually measured.
- Test aggregation without double counting, navigation, stable selection and
  narrow windows where the change affects them. Use the GUI and mobile screenshot
  recipes for visual verification. Render the same scene, size, and theme before
  and after a change, then compare with `agent-snip image diff <before.png> <after.png>`.
  Use `agent-snip screen capture` when OS window behavior matters and termctrl
  for the CLI. Review live captures for machine data before sharing evidence.
- Use `rg` or codegraph for searches, `.tmp/` for temporary artifacts, and
  `.workspaces/` for worktrees. Never use heredocs.
- Preserve unrelated work and unowned files. Stop and resync on concurrent index
  changes or Git conflicts; never stage, reset, or commit another agent's work.
- Update `docs/REFERENCE.md` for user-visible behavior changes. Update
  `skills/syswatch/SKILL.md` and its `last_modified` in the same change as any
  CLI command, argument, flag, default, output, environment variable or side
  effect.
- Show only the made-up computer of `crates/gui/examples/screenshots/demo.rs` in anything
  public. Renew the README's pictures with `just snaps` only for a release.
- Codes such as `P03` refer to entries in `glossary/site/entries.js`; `glossary/captures.mjs`
  names their source. In the same commit as an interface change, run `just glossary CODE...`
  for the changed parts, look at the new pictures and correct the text. Give a new part an
  entry and a capture. For a removed part, delete its entry, capture and media, and add its
  code to `retired`. Never renumber or reuse a code.
- Persist standing guidance here by updating the relevant rule in place. Keep
  task history, progress, handoffs, and temporary approvals out of this file.
- Release SysWatch without asking Alex: tag and publish as `docs/RELEASING.md` describes when a
  finished change reaches people only through a release and its checks pass. Never publish to
  another destination, such as crates.io, or deploy to production without his explicit
  authorization. Before committing or pushing, inspect the destination
  and changes for private internal domains; never put them on GitHub.

See `docs/REFERENCE.md` for the maintained user-facing behavior reference.
