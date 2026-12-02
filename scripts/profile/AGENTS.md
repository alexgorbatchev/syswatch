# Profiling the idle app

`just profile` holds the app to its budgets. The tools here tell where the time
goes: use them when a budget is passed or idle CPU is to be lowered, before
changing code. `measure.py` works on Linux and macOS (Python 3.9+ stdlib only);
the call-stack and probe tools are for Linux with X11 and need `Xvfb`, `perf`,
`cc` and Python 3. Run them from the repository root.

## Measure

`just idle-memory` builds the release GUI and runs vendored
`scripts/profile/measure.py` (copied verbatim from `ai-registry`
`cpu-mem-debugging/scripts/measure.py`; run `python3 -I scripts/profile/measure.py --help`
for flags) with `--isolate-env` and `--memmap`. On Linux it allocates a private
Xvfb display (`--mode xvfb`, needing `Xvfb` and `xwininfo` alongside the app's
usual libraries and Vulkan driver, without `xvfb-run` or `xauth`) and waits for
the `"SysWatch":` window; on macOS it runs in `--mode plain`. After a 60-second
warm-up, it samples once a second for 40 seconds and prints total and per-thread
CPU, wake-ups/sec, peak/median RSS (plus PSS/Private_Dirty on Linux or
`phys_footprint` on macOS), and a memory-mapping breakdown. It exits `0` within
100 MB (100,000,000 bytes), `1` above 100 MB, and `2` on invalid arguments,
crash, readiness timeout, or unreadable metrics. The result depends on the
driver, process count and captured history. The gate runs separately from
`just check`.

1. Run `just gui setup` and `export LIBRARY_PATH=$PWD/.cache/linkdeps`.
2. Build as released, with symbols:
   `CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=line-tables-only cargo build --release --locked -p syswatch-gui --target-dir target/prof`.
   Copy `target/prof/release/syswatch-gui` aside before building a change, so both can run.
3. Run `python3 -I scripts/profile/measure.py --mode xvfb --isolate-env --ready-window '"SysWatch":' --warmup 15 --duration 40 --memmap -- <binary>` (on macOS, pass `--mode plain` without `--ready-window`). It prints each
   thread's share of one core, wake-ups a second, memory summary, and top mappings. `syswatch-collec`
   samples; the thread named like the binary that uses most is the main thread;
   `[vk…]` and the other threads named like the binary are the GPU driver's.

Other work on the machine moves every number. Alternate the binaries compared
(or use `compare.py` / `sweep.py` from the `cpu-mem-debugging` skill), repeat
each at least twice, and report every run, not an average. `measure.py --mode xvfb`
allocates its own free display and cleans up both `Xvfb` and the target process
group on exit. End only the processes a run started.

## Record call stacks

Drawing nests too deep for `perf` to follow without frame pointers, so build
with them, into a directory of its own:
`RUSTFLAGS="-C force-frame-pointers=yes" cargo build --profile profiling --locked -p syswatch-gui --target-dir target/fp`.

`bash scripts/profile/record.sh <binary> 40 <display-number> <out>` writes
`<out>.data` and `<out>.stacks.txt` and lists the threads with their numbers. It
runs `perf` through `sudo -n`; never change system settings such as
`perf_event_paranoid` for it. Pass `dwarf` as a fifth argument for a binary
without frame pointers: that tells functions, and callers only of shallow stacks.

Read `<out>.stacks.txt` with these, each of which documents its arguments at its top:

| Script | Tells |
| :--- | :--- |
| `stages.py` | The main thread's second by stage: pushes, layout, painting, presenting, the refresh timer, waiting |
| `views.py` | What drawing costs for each view, and by named function |
| `bursts.py` | Redraws a second, and the share of time between them |
| `tree.py` | The call tree under one function, such as `Collector>::sample_at` |
| `functions.py` | Functions by their own time, under one function or outside others |

Samples in libraries without frame pointers, the GPU driver and the C library
among them, have no callers: `stages.py` counts them by file. Time in `[vdso]` on
the main thread is clock reads, which wake-ups cause as well as loops:
`bash scripts/profile/clock-reads.sh <binary> <display-number> <out.txt>` counts
the reads and where they come from.

`stages.py` and `views.py` find a frame by `{closure#10}::{closure#4}`, the name
GPUI 0.3.10 compiles its frame callback to. After a GPUI change, find the new name
with `tree.py <stacks> <main-thread> start_refresh_loop 8` and update both.

## Measure sampling alone

`scripts/profile/probes` is a package outside the workspace. Run one with
`cargo run --release --manifest-path scripts/profile/probes/Cargo.toml --bin <name>`:

| Probe | Tells |
| :--- | :--- |
| `sample` | What the collector's sample costs when it reads processes and when it does not, and a 3 s cycle's share of one core |
| `parts` | What each part of a sample without processes costs, and alternatives to it |
| `files` | What reading each file of every process costs: read whole, opened and read once, and through a descriptor kept open |
| `readers` | What a scan of every process costs through sysinfo, the procfs crate and kept descriptors |

`sample` reads several times in a row, so the live sampling thread costs somewhat
more: it starts cold each second and reads sensors every 5 s. Count a running
app's system calls with `sudo -n strace -f -c -p <pid>`, and see the files with
`-e trace=openat,readlink`.

## What the tools cannot change

- GPUI's X11 client wakes the main thread at the display's refresh rate while the
  window is visible, drawn or not. Its cost shows as the refresh timer, waiting
  and `[vdso]`.
- Each frame drawn costs time in the GPU driver and a copy to the X server under
  Xvfb, beside what the app builds, lays out and paints. The driver also keeps
  threads of its own.
- Sampling is mostly the kernel writing `/proc` files. Fewer reads and fewer
  files lower it; parsing hardly matters.

## Keep the tools working

- After changing a script or probe, run it once and read its output.
- Keep recordings, binaries and other output in `.tmp/`.
- Give every cargo build of another worktree its own target directory: tests
  compile their source directory in, and a shared one runs stale tests.
