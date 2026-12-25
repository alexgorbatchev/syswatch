//! Per-process network bandwidth — native `NETLINK_SOCK_DIAG` on Linux,
//! persistent streaming `nettop` on macOS.
//!
//! **Linux**: queries `NETLINK_SOCK_DIAG` (`INET_DIAG_INFO` / `struct tcp_info`)
//! directly in Rust for per-socket cumulative TCP byte counters, paired with a
//! cached `/proc/<pid>/fd` `inode -> pid` map. No `ss` subprocess is spawned.
//! These are real per-PID TCP measurements for processes readable by the
//! current user (`estimated = false`).
//!
//! **macOS**: runs a single lazily-started streaming `nettop -P -L 0 -s 2`
//! subprocess that reports true per-process byte counters from kernel `ntstat`
//! (no sudo) without paying the per-poll respawn cost of `-L 1`, writing into
//! a pseudo-terminal so each sample arrives as it is taken. If `nettop`
//! is unavailable, falls back to connection-count attribution via `lsof`
//! (`estimated = true`).
//!
//! Lazy startup: `ProcessBandwidthCollector::new()` spawns no background
//! thread or child process until `sample()` actually triggers collection, so
//! consumers with `Probes::process_network == false` pay zero idle overhead.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
#[cfg(not(target_os = "macos"))]
use std::sync::mpsc::{SyncSender, TrySendError};
#[cfg(target_os = "macos")]
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", test))]
use netwatch_sdk::collectors::connections::ConnectionDetail;
#[cfg(any(target_os = "macos", test))]
use std::io::BufRead;

#[cfg(target_os = "macos")]
use super::command::run_with_timeout;
use super::model::InterfaceTick;
#[cfg(target_os = "linux")]
use super::sock_diag::LinuxBandwidthState;

const REFRESH: Duration = Duration::from_secs(2);
#[cfg(target_os = "macos")]
const COMMAND_TIMEOUT: Duration = Duration::from_millis(1500);
/// Top-N cap matches the "top X procs" intuition without unbounded
/// growth on hosts with thousands of connections.
pub(super) const MAX_PROCS: usize = 256;

/// Per-PID (rx_rate, tx_rate) map plus the estimated-vs-measured flag.
type BandwidthResult = (HashMap<u32, (f64, f64)>, bool);

struct WorkerHandle {
    #[cfg(not(target_os = "macos"))]
    request_tx: Option<SyncSender<Vec<InterfaceTick>>>,
    #[cfg(target_os = "macos")]
    latest_net: Arc<Mutex<Vec<InterfaceTick>>>,
    #[cfg(target_os = "macos")]
    stop: Arc<(Mutex<bool>, Condvar)>,
    #[cfg(target_os = "macos")]
    child: Arc<Mutex<Option<std::process::Child>>>,
    result_rx: Receiver<BandwidthResult>,
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            let (lock, cvar) = &*self.stop;
            if let Ok(mut stopped) = lock.lock() {
                *stopped = true;
                cvar.notify_all();
            }
            if let Ok(mut guard) = self.child.lock() {
                if let Some(child) = guard.take() {
                    stop_stream(child);
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            // Dropping the sender wakes the worker's `recv()` with `Err`,
            // ending the thread and closing its netlink socket.
            self.request_tx.take();
        }
    }
}

pub struct ProcessBandwidthCollector {
    last_request_at: Option<Instant>,
    cached: HashMap<u32, (f64, f64)>, // pid -> (rx_rate, tx_rate)
    /// Whether `cached` came from an approximation (`true`) or real kernel
    /// per-PID counters (`false`). Drives the `~` marker on NET headers.
    cached_estimated: bool,
    in_flight: bool,
    worker: Option<WorkerHandle>,
}

impl ProcessBandwidthCollector {
    pub fn new() -> Self {
        Self {
            // Defer starting the background thread until the first refresh
            // interval elapses so unused collectors spawn zero threads or
            // subprocesses and frame 0 stays instantaneous.
            last_request_at: Some(Instant::now()),
            cached: HashMap::new(),
            cached_estimated: true,
            in_flight: false,
            worker: None,
        }
    }

    /// Returns the per-PID rate map plus whether it is an estimate or
    /// measured. Re-collects at most every `REFRESH`; otherwise returns the
    /// cached map.
    pub fn sample(&mut self, current_net: &[InterfaceTick]) -> BandwidthResult {
        if let Some(worker) = self.worker.as_ref() {
            while let Ok((result, estimated)) = worker.result_rx.try_recv() {
                self.cached = result;
                self.cached_estimated = estimated;
                self.in_flight = false;
            }
        }

        let stale = self
            .last_request_at
            .map(|t| t.elapsed() >= REFRESH)
            .unwrap_or(true);
        if stale && !self.in_flight {
            self.trigger_sample(current_net);
        }
        (self.cached.clone(), self.cached_estimated)
    }

    fn trigger_sample(&mut self, current_net: &[InterfaceTick]) {
        if self.worker.is_none() {
            self.worker = spawn_worker(current_net);
        }
        let Some(worker) = self.worker.as_mut() else {
            return;
        };

        #[cfg(target_os = "macos")]
        {
            if let Ok(mut latest) = worker.latest_net.lock() {
                *latest = current_net.to_vec();
            }
            self.last_request_at = Some(Instant::now());
        }

        #[cfg(not(target_os = "macos"))]
        {
            if let Some(tx) = worker.request_tx.as_ref() {
                match tx.try_send(current_net.to_vec()) {
                    Ok(()) => {
                        self.in_flight = true;
                        self.last_request_at = Some(Instant::now());
                    }
                    Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Disconnected(_)) => {
                        worker.request_tx = None;
                        self.in_flight = false;
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn spawn_worker(_initial_net: &[InterfaceTick]) -> Option<WorkerHandle> {
    let (request_tx, request_rx) = mpsc::sync_channel(1);
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("syswatch-proc-bandwidth".into())
        .spawn(move || bandwidth_worker(request_rx, result_tx))
        .ok()?;
    Some(WorkerHandle {
        request_tx: Some(request_tx),
        result_rx,
    })
}

#[cfg(not(target_os = "macos"))]
fn bandwidth_worker(
    request_rx: Receiver<Vec<InterfaceTick>>,
    result_tx: mpsc::Sender<BandwidthResult>,
) {
    #[cfg(target_os = "linux")]
    let mut state = LinuxBandwidthState::default();

    while let Ok(_current_net) = request_rx.recv() {
        #[cfg(target_os = "linux")]
        let result = match state.sample() {
            Some(measured) => (measured, false),
            None => (HashMap::new(), true),
        };
        #[cfg(not(target_os = "linux"))]
        let result = (HashMap::new(), true);

        if result_tx.send(result).is_err() {
            return;
        }
    }
}

// ── macOS persistent streaming nettop ──────────────────────────────

#[cfg(target_os = "macos")]
const STREAM_BACKOFF_INITIAL: Duration = Duration::from_secs(1);
#[cfg(target_os = "macos")]
const STREAM_BACKOFF_MAX: Duration = Duration::from_secs(30);

#[cfg(target_os = "macos")]
fn spawn_worker(initial_net: &[InterfaceTick]) -> Option<WorkerHandle> {
    let (result_tx, result_rx) = mpsc::channel();
    let latest_net = Arc::new(Mutex::new(initial_net.to_vec()));
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let child = Arc::new(Mutex::new(None));

    let latest_clone = Arc::clone(&latest_net);
    let stop_clone = Arc::clone(&stop);
    let child_clone = Arc::clone(&child);

    std::thread::Builder::new()
        .name("syswatch-proc-bandwidth".into())
        .spawn(move || {
            macos_streaming_worker(result_tx, latest_clone, stop_clone, child_clone);
        })
        .ok()?;

    Some(WorkerHandle {
        latest_net,
        stop,
        child,
        result_rx,
    })
}

#[cfg(target_os = "macos")]
fn is_stopped(stop: &(Mutex<bool>, Condvar)) -> bool {
    stop.0.lock().map(|g| *g).unwrap_or(true)
}

#[cfg(target_os = "macos")]
fn wait_or_stop(stop: &(Mutex<bool>, Condvar), dur: Duration) -> bool {
    let (lock, cvar) = stop;
    let Ok(guard) = lock.lock() else {
        return true;
    };
    if *guard {
        return true;
    }
    let Ok((guard, _)) = cvar.wait_timeout(guard, dur) else {
        return true;
    };
    *guard
}

#[cfg(target_os = "macos")]
fn macos_streaming_worker(
    result_tx: mpsc::Sender<BandwidthResult>,
    latest_net: Arc<Mutex<Vec<InterfaceTick>>>,
    stop: Arc<(Mutex<bool>, Condvar)>,
    child_slot: Arc<Mutex<Option<std::process::Child>>>,
) {
    use std::io::BufReader;

    let mut backoff = STREAM_BACKOFF_INITIAL;

    while !is_stopped(&stop) {
        // -L 0 streams CSV snapshots indefinitely every `-s 2` seconds.
        // -t external keeps loopback traffic out of the counters so the
        // numbers describe the wire, matching the host-level KPIs.
        let spawned = spawn_stream(
            "nettop",
            &[
                "-P",
                "-J",
                "bytes_in,bytes_out",
                "-t",
                "external",
                "-x",
                "-L",
                "0",
                "-s",
                "2",
            ],
        );

        let Ok((child, output)) = spawned else {
            // nettop missing or blocked: emit a fallback estimate and wait.
            let net = latest_net.lock().map(|g| g.clone()).unwrap_or_default();
            if result_tx.send((compute_approx(&net), true)).is_err() {
                return;
            }
            if wait_or_stop(&stop, backoff) {
                return;
            }
            backoff = (backoff * 2).min(STREAM_BACKOFF_MAX);
            continue;
        };

        if let Ok(mut slot) = child_slot.lock() {
            *slot = Some(child);
        }

        let mut disconnected = false;
        let quiet = quiet_for(&output, SAMPLE_SETTLE);
        let batches = drive_nettop_stream(BufReader::new(output), quiet, |rates| {
            if result_tx.send((rates, false)).is_err() {
                disconnected = true;
                false
            } else {
                !is_stopped(&stop)
            }
        });

        // Reap the child if Drop has not already taken it.
        if let Ok(mut slot) = child_slot.lock() {
            if let Some(child) = slot.take() {
                stop_stream(child);
            }
        }

        if disconnected || is_stopped(&stop) {
            return;
        }

        if batches > 0 {
            backoff = STREAM_BACKOFF_INITIAL;
        } else {
            let net = latest_net.lock().map(|g| g.clone()).unwrap_or_default();
            if result_tx.send((compute_approx(&net), true)).is_err() {
                return;
            }
        }

        if wait_or_stop(&stop, backoff) {
            return;
        }
        backoff = (backoff * 2).min(STREAM_BACKOFF_MAX);
    }
}

/// Spawn a long-running child whose stdout is read as a stream, returning the
/// child and the reading end of its output.
///
/// Stdout is a pseudo-terminal in raw mode. Into a pipe `nettop` writes in
/// blocks: ten samples taken 2 s apart reached the reader at once, the oldest
/// 18 s late. Into a terminal its output is line-buffered and every sample
/// arrives as it is taken, at the same CPU cost (about 1.6% of one core on an
/// M4 Pro either way). Raw mode keeps the bytes as written, without `\r\n`.
/// Reading ends once the child and every copy of the terminal are gone, at end
/// of file or with `EIO`, as Linux reports it.
///
/// Stdin is a pipe that the returned `Child` keeps open until it is dropped.
/// `nettop` watches stdin for keystrokes even in logging mode: on `/dev/null`
/// the descriptor is permanently readable at end of file and nettop spins on
/// it, measured at about 1.4 cores on an M4 Pro, against under 2% of one core
/// with an open pipe and the same sample cadence and counters.
///
/// The returned `Child` is a shell that runs `program` and kills it when that
/// pipe closes. The pipe closes however this process ends, also when it is
/// killed or exits without running destructors. `nettop` itself never exits
/// then: it kept running for weeks, spinning on the closed pipe. Stop the
/// stream with `stop_stream`, never by killing the shell alone.
#[cfg(any(target_os = "macos", test))]
fn spawn_stream(
    program: &str,
    args: &[&str],
) -> std::io::Result<(std::process::Child, std::fs::File)> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let (reader, terminal) = open_raw_pty()?;
    let child = Command::new("/bin/sh")
        .args(["-c", STREAM_GUARD, "sh", program])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::from(terminal))
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok((child, reader))
}

/// Runs its arguments as a command until that command's stdin, which nothing
/// is written to, reaches end of file. The command gets that stdin through
/// descriptor 3, as a shell gives a background command `/dev/null`. The shell
/// lets go of the terminal, so that reading it ends when the command does.
#[cfg(any(target_os = "macos", test))]
const STREAM_GUARD: &str =
    r#"exec 3<&0; "$@" <&3 3<&- & exec 3<&- >/dev/null; read -r _; kill -9 $!"#;

/// Kill what `spawn_stream` started, the shell and its program, and reap it.
#[cfg(any(target_os = "macos", test))]
fn stop_stream(mut child: std::process::Child) {
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: `kill` takes no pointers. The child leads its own process
        // group and has not been reaped, so its id names no other group.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.wait();
}

/// A pseudo-terminal's controller and raw-mode terminal side, both closed on
/// `exec` so only the descriptor a child is given keeps the terminal open.
#[cfg(any(target_os = "macos", test))]
fn open_raw_pty() -> std::io::Result<(std::fs::File, std::os::fd::OwnedFd)> {
    use std::io::Error;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let (mut controller, mut terminal) = (-1, -1);
    // SAFETY: both out-pointers refer to live `c_int`s; the name, termios and
    // window-size arguments may be null.
    let rc = unsafe {
        libc::openpty(
            &mut controller,
            &mut terminal,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `openpty` succeeded, so both descriptors are open and owned
    // by nothing else.
    let (controller, terminal) = unsafe {
        (
            OwnedFd::from_raw_fd(controller),
            OwnedFd::from_raw_fd(terminal),
        )
    };
    for fd in [&controller, &terminal] {
        // SAFETY: `fd` is an open descriptor this function owns.
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(Error::last_os_error());
        }
    }
    // SAFETY: `termios` is plain data that `tcgetattr` fills in before it is
    // read, and `terminal` is an open terminal descriptor.
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(terminal.as_raw_fd(), &mut termios) != 0 {
            return Err(Error::last_os_error());
        }
        libc::cfmakeraw(&mut termios);
        if libc::tcsetattr(terminal.as_raw_fd(), libc::TCSANOW, &termios) != 0 {
            return Err(Error::last_os_error());
        }
    }
    Ok((std::fs::File::from(controller), terminal))
}

/// How long `nettop`'s output stays silent before the sample being read is
/// taken as whole. Its rows come microseconds apart, its samples seconds.
#[cfg(target_os = "macos")]
const SAMPLE_SETTLE: Duration = Duration::from_millis(100);

/// A check that `output` has nothing to read for `settle`. An error or a
/// closed descriptor counts as not quiet, so the next read reports it.
#[cfg(any(target_os = "macos", test))]
fn quiet_for(output: &std::fs::File, settle: Duration) -> impl FnMut() -> bool + use<> {
    use std::os::fd::AsRawFd;

    let fd = output.as_raw_fd();
    let timeout = libc::c_int::try_from(settle.as_millis()).unwrap_or(libc::c_int::MAX);
    move || {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `poll` is one live `pollfd`. The reader that owns `fd` is
        // alive for every call, which only happens while it reads.
        unsafe { libc::poll(&mut poll, 1, timeout) == 0 }
    }
}

/// pid → cumulative (bytes_in, bytes_out) as `nettop` reports them.
#[cfg(any(target_os = "macos", test))]
type NettopCounters = HashMap<u32, (u64, u64)>;

/// Seconds since midnight of a `nettop` time such as `09:15:47.413155`.
#[cfg(any(target_os = "macos", test))]
fn nettop_clock(text: &str) -> Option<f64> {
    let mut parts = text.split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let hours: f64 = hours.parse().ok()?;
    let minutes: f64 = minutes.parse().ok()?;
    let seconds: f64 = seconds.parse().ok()?;
    Some(hours * 3600. + minutes * 60. + seconds)
}

/// Incrementally splits a `nettop -P -J bytes_in,bytes_out -x -L 0` stream
/// into per-sample counter batches, each at the time `nettop` took it.
///
/// `nettop -L 0` repeats its CSV header (`time,,bytes_in,bytes_out,`) before
/// each sample; blank lines and EOF also flush any pending batch. Samples can
/// still reach the reader unevenly, as they do in blocks through a pipe: only
/// the times on its rows tell how far apart they were taken.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct NettopBatchAccumulator {
    current: NettopCounters,
    /// Seconds since midnight of the batch's first row.
    started_at: Option<f64>,
}

#[cfg(any(target_os = "macos", test))]
impl NettopBatchAccumulator {
    fn push_line(&mut self, line: &str) -> Option<(NettopCounters, f64)> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return self.finish();
        }
        if is_nettop_header(trimmed) {
            return self.finish();
        }
        let taken = trimmed.split(',').next().and_then(nettop_clock);
        if let (Some(taken), Some((pid, bytes_in, bytes_out))) = (taken, parse_nettop_row(trimmed))
        {
            self.started_at.get_or_insert(taken);
            let entry = self.current.entry(pid).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(bytes_in);
            entry.1 = entry.1.saturating_add(bytes_out);
        }
        None
    }

    /// Whether rows have been read that no batch has taken yet.
    fn is_pending(&self) -> bool {
        !self.current.is_empty()
    }

    fn finish(&mut self) -> Option<(NettopCounters, f64)> {
        if self.current.is_empty() {
            self.started_at = None;
            return None;
        }
        let batch = std::mem::take(&mut self.current);
        let at = self.started_at.take()?;
        Some((batch, at))
    }
}

/// Converts consecutive cumulative `nettop` counter snapshots into per-PID
/// byte/sec rates over the time `nettop` tells between them.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct NettopRateDelta {
    prev: Option<(NettopCounters, f64)>,
}

/// Batches taken closer together than this are parts of one `nettop` sample,
/// split by a pause in its output; samples are `-s 2` seconds apart.
#[cfg(any(target_os = "macos", test))]
const ONE_SAMPLE: f64 = 1.;

#[cfg(any(target_os = "macos", test))]
impl NettopRateDelta {
    /// Rates since the previous sample, or `None` when `cur` continues the
    /// previous sample, whose counters it then completes.
    fn update(&mut self, cur: NettopCounters, at: f64) -> Option<HashMap<u32, (f64, f64)>> {
        let Some((mut prev, prev_at)) = self.prev.take() else {
            self.prev = Some((cur, at));
            return Some(HashMap::new());
        };
        // Past midnight the clock starts over.
        let dt = match at - prev_at {
            dt if dt < 0. => dt + 86_400.,
            dt => dt,
        };
        if dt < ONE_SAMPLE {
            prev.extend(cur);
            self.prev = Some((prev, prev_at));
            return None;
        }
        let rates: HashMap<u32, (f64, f64)> = cur
            .iter()
            .filter_map(|(pid, &(rx, tx))| {
                // PIDs without a previous sample wait a round;
                // saturating_sub absorbs pid-reuse counter resets.
                let &(prx, ptx) = prev.get(pid)?;
                Some((
                    *pid,
                    (
                        rx.saturating_sub(prx) as f64 / dt,
                        tx.saturating_sub(ptx) as f64 / dt,
                    ),
                ))
            })
            .collect();
        self.prev = Some((cur, at));
        Some(cap_top_rates(rates))
    }
}

/// Drive a streaming `nettop` CSV reader, invoking `on_rates` after every
/// completed sample. Returning `false` from `on_rates` stops reading early.
/// Returns the number of batches processed.
///
/// `nettop` ends a sample with nothing: only the next sample's header, a whole
/// interval later, would close it. So when everything read so far is used up
/// mid-batch, `quiet` is asked whether more output is coming; `true` (nothing
/// arrived for a moment) closes the batch as soon as its rows are in.
#[cfg(any(target_os = "macos", test))]
fn drive_nettop_stream<R, FQuiet, FOut>(
    mut reader: std::io::BufReader<R>,
    mut quiet: FQuiet,
    mut on_rates: FOut,
) -> usize
where
    R: std::io::Read,
    FQuiet: FnMut() -> bool,
    FOut: FnMut(HashMap<u32, (f64, f64)>) -> bool,
{
    let mut acc = NettopBatchAccumulator::default();
    let mut delta = NettopRateDelta::default();
    let mut line = String::new();
    let mut batches = 0usize;
    let mut take = |(counters, at), batches: &mut usize| {
        *batches += 1;
        delta.update(counters, at).is_none_or(&mut on_rates)
    };

    loop {
        let flushed = if reader.buffer().is_empty() && acc.is_pending() && quiet() {
            acc.finish()
        } else {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => acc.push_line(&line),
            }
        };
        if let Some(batch) = flushed {
            if !take(batch, &mut batches) {
                return batches;
            }
        }
    }

    if let Some(batch) = acc.finish() {
        take(batch, &mut batches);
    }

    batches
}

#[cfg(any(target_os = "macos", test))]
fn is_nettop_header(line: &str) -> bool {
    line.starts_with("time,") && line.contains("bytes_in") && line.contains("bytes_out")
}

/// Parse one `nettop -P -J bytes_in,bytes_out -x` CSV data row into
/// `(pid, bytes_in, bytes_out)`. Row shape:
/// `time,name.pid,bytes_in,bytes_out,` — the name is nettop-truncated but the
/// pid after the last dot survives, and a name containing commas just widens
/// the row (byte columns are anchored to the end).
#[cfg(any(target_os = "macos", test))]
fn parse_nettop_row(line: &str) -> Option<(u32, u64, u64)> {
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() < 4 {
        return None;
    }
    let n = fields.len();
    // Trailing comma yields an empty last field; tolerate its absence.
    let (in_idx, out_idx) = if fields[n - 1].is_empty() {
        (n - 3, n - 2)
    } else {
        (n - 2, n - 1)
    };
    let bytes_in = fields[in_idx].parse::<u64>().ok()?;
    let bytes_out = fields[out_idx].parse::<u64>().ok()?;
    let name_pid = fields[1..in_idx].join(",");
    let (_, pid_str) = name_pid.rsplit_once('.')?;
    let pid = pid_str.parse::<u32>().ok()?;
    Some((pid, bytes_in, bytes_out))
}

pub(super) fn cap_top_rates(rates: HashMap<u32, (f64, f64)>) -> HashMap<u32, (f64, f64)> {
    if rates.len() <= MAX_PROCS {
        return rates;
    }
    let mut ordered: Vec<(u32, (f64, f64))> = rates.into_iter().collect();
    ordered.sort_by(|a, b| {
        let ta = a.1 .0 + a.1 .1;
        let tb = b.1 .0 + b.1 .1;
        tb.total_cmp(&ta).then_with(|| a.0.cmp(&b.0))
    });
    ordered.truncate(MAX_PROCS);
    ordered.into_iter().collect()
}

// ── macOS fallback attribution (when nettop is unavailable) ────────

#[cfg(target_os = "macos")]
fn compute_approx(current_net: &[InterfaceTick]) -> HashMap<u32, (f64, f64)> {
    let text = run_with_timeout("lsof", &["-i", "-n", "-P", "-F", "pcPtTn"], COMMAND_TIMEOUT)
        .unwrap_or_default();
    approx_from(&parse_macos_lsof_connections(&text), current_net)
}

/// Split non-loopback interface throughput across processes by their
/// share of attributable connections. Pure so tests can drive it with
/// synthetic connections + interfaces.
#[cfg(any(target_os = "macos", test))]
fn approx_from(
    conns: &[ConnectionDetail],
    current_net: &[InterfaceTick],
) -> HashMap<u32, (f64, f64)> {
    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut total: u32 = 0;
    for c in conns {
        let Some(pid) = c.pid else { continue };
        if !counts_toward_attribution(c) {
            continue;
        }
        *counts.entry(pid).or_insert(0) += 1;
        total += 1;
    }
    if total == 0 {
        return HashMap::new();
    }

    // Loopback stays out of the totals: local app↔db traffic shows up
    // as both rx and tx on lo and would otherwise be handed to procs
    // that only hold internet connections.
    let (rx_total, tx_total) = current_net
        .iter()
        .filter(|i| !is_loopback_iface(&i.name))
        .fold((0.0, 0.0), |acc, i| (acc.0 + i.rx_rate, acc.1 + i.tx_rate));

    let mut by_count: Vec<(u32, u32)> = counts.into_iter().collect();
    by_count.sort_by_key(|&(_, c)| std::cmp::Reverse(c));
    by_count.truncate(MAX_PROCS);
    by_count
        .into_iter()
        .map(|(pid, count)| {
            let fraction = count as f64 / total as f64;
            (pid, (rx_total * fraction, tx_total * fraction))
        })
        .collect()
}

/// Which sockets earn a slice of the throughput pool: TCP ESTABLISHED plus
/// connected UDP (QUIC). Loopback flows never count.
#[cfg(any(target_os = "macos", test))]
fn counts_toward_attribution(c: &ConnectionDetail) -> bool {
    if is_loopback_addr(&c.local_addr) || is_loopback_addr(&c.remote_addr) {
        return false;
    }
    if c.state == "ESTABLISHED" {
        return true;
    }
    c.protocol.eq_ignore_ascii_case("udp") && has_peer(&c.remote_addr)
}

#[cfg(any(target_os = "macos", test))]
fn has_peer(addr: &str) -> bool {
    !addr.is_empty() && !addr.ends_with(":*")
}

#[cfg(any(target_os = "macos", test))]
fn is_loopback_addr(addr: &str) -> bool {
    addr.starts_with("127.") || addr.starts_with("::1") || addr.starts_with("[::1")
}

#[cfg(any(target_os = "macos", test))]
fn is_loopback_iface(name: &str) -> bool {
    name == "lo"
        || (name.len() > 2
            && name.starts_with("lo")
            && name[2..].chars().all(|c| c.is_ascii_digit()))
}

/// Parse `lsof -F` output: one field per line, tagged by its first character.
/// A process (`p`) or descriptor (`f`) line ends the connection before it.
#[cfg(any(target_os = "macos", test))]
fn parse_macos_lsof_connections(text: &str) -> Vec<ConnectionDetail> {
    let mut connections = Vec::new();
    let mut current = ConnectionDetail {
        protocol: String::new(),
        local_addr: String::new(),
        remote_addr: String::new(),
        state: String::new(),
        pid: None,
        process_name: None,
        kernel_rtt_us: None,
        rx_bytes: None,
        tx_bytes: None,
    };
    let mut connected = false;
    let address = |text: &str| text.trim_matches(|c| c == '[' || c == ']').to_string();

    for line in text.lines() {
        let Some(tag) = line.chars().next() else {
            continue;
        };
        let value = &line[tag.len_utf8()..];
        if matches!(tag, 'p' | 'f') && std::mem::take(&mut connected) {
            connections.push(current.clone());
        }
        match tag {
            'p' => {
                current.pid = value.parse().ok();
                current.process_name = None;
            }
            'c' => current.process_name = Some(value.to_string()),
            'f' => {
                current.protocol.clear();
                current.state.clear();
            }
            'P' => current.protocol = value.to_string(),
            'T' => {
                if let Some(state) = value.strip_prefix("ST=") {
                    current.state = state.to_string();
                }
            }
            'n' => {
                (current.local_addr, current.remote_addr) = match value.split_once("->") {
                    Some((local, remote)) => (address(local), address(remote)),
                    None => (value.to_string(), "*:*".to_string()),
                };
                connected = true;
            }
            _ => {}
        }
    }
    if connected {
        connections.push(current);
    }
    connections
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn never_quiet() -> bool {
        false
    }

    fn parse_nettop(text: &str) -> NettopCounters {
        let mut acc = NettopBatchAccumulator::default();
        for line in text.lines() {
            let _ = acc.push_line(line);
        }
        acc.finish().map(|(batch, _)| batch).unwrap_or_default()
    }

    #[test]
    fn collector_starts_worker_lazily_and_short_circuits_within_refresh() {
        let mut c = ProcessBandwidthCollector::new();
        assert!(c.worker.is_none());
        let _ = c.sample(&[]);
        assert!(c.worker.is_none());
        let first_at = c.last_request_at;
        let _ = c.sample(&[]);
        assert_eq!(c.last_request_at, first_at);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_collector_reports_measured_rates_without_ss() {
        let mut c = ProcessBandwidthCollector::new();
        // Force immediate trigger (simulates REFRESH having elapsed).
        c.last_request_at = None;
        let _ = c.sample(&[]);
        assert!(c.worker.is_some());

        // Wait for the worker thread to complete its sock_diag priming sample.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut estimated = true;
        while Instant::now() < deadline {
            let (_, est) = c.sample(&[]);
            estimated = est;
            if !estimated {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !estimated,
            "Linux collector must report measured (not estimated) rates via sock_diag"
        );
    }

    // ── streaming child process ─────────────────────────────────────

    #[test]
    fn stream_child_stdin_stays_open_while_child_runs() {
        // A reader of stdin that has not hit end of file after a pause proves
        // the descriptor is a pipe held open, not `/dev/null`, which nettop
        // would poll in a busy loop.
        let script = "exec 3<&0; cat <&3 >/dev/null & c=$!; sleep 0.3; \
                      if kill -0 $c 2>/dev/null; then echo open; else echo closed; fi; \
                      kill $c 2>/dev/null";
        let (child, output) = spawn_stream("sh", &["-c", script]).expect("spawn sh");
        let mut line = String::new();
        std::io::BufReader::new(output)
            .read_line(&mut line)
            .expect("read");
        stop_stream(child);
        assert_eq!(line.trim(), "open");
    }

    /// Starts a stream of a program that ignores a closed stdin, as nettop does,
    /// and returns the program's own PID with it.
    fn stream_ignoring_stdin() -> (std::process::Child, std::fs::File, libc::pid_t) {
        let (child, output) =
            spawn_stream("sh", &["-c", "echo $$; exec sleep 60"]).expect("spawn sh");
        let mut line = String::new();
        let mut output = std::io::BufReader::new(output);
        output.read_line(&mut line).expect("read");
        let pid = line.trim().parse().expect("a PID");
        (child, output.into_inner(), pid)
    }

    /// Whether `pid` is gone within a few seconds.
    fn ends(pid: libc::pid_t) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            // SAFETY: signal 0 only asks whether the process exists.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: as above; the test does not leave its program behind.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        false
    }

    #[test]
    fn stream_program_ends_when_its_owner_is_gone() {
        // Closing the descriptors without a signal is what the system does for
        // an app that was killed.
        let (mut child, output, pid) = stream_ignoring_stdin();
        drop(child.stdin.take());
        drop(output);
        let ended = ends(pid);
        stop_stream(child);
        assert!(ended, "the program outlived its owner");
    }

    #[test]
    fn stopping_a_stream_ends_its_program() {
        let (child, _output, pid) = stream_ignoring_stdin();
        stop_stream(child);
        assert!(ends(pid), "the program outlived the stream");
    }

    /// Reads every line of `output` until end of file or the `EIO` Linux
    /// reports once no process holds the terminal.
    fn read_until_closed(output: std::fs::File) -> Vec<u8> {
        use std::io::Read;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 256];
        let mut output = output;
        while let Ok(n @ 1..) = output.read(&mut buf) {
            bytes.extend_from_slice(&buf[..n]);
        }
        bytes
    }

    #[test]
    fn stream_child_writes_to_a_raw_terminal() {
        // nettop buffers whole blocks into a pipe; on a terminal it writes each
        // line as it goes. Raw mode passes the bytes through without `\r\n`.
        let (child, output) =
            spawn_stream("sh", &["-c", "if [ -t 1 ]; then printf 'tty\\na\\n'; fi"])
                .expect("spawn sh");
        let bytes = read_until_closed(output);
        stop_stream(child);
        assert_eq!(String::from_utf8_lossy(&bytes), "tty\na\n");
    }

    #[test]
    fn stream_child_lines_arrive_while_it_still_runs() {
        // Perl's stdout, like nettop's, is line-buffered only on a terminal: into
        // a pipe this line would wait for the child to exit 30 s later.
        let (child, output) =
            spawn_stream("perl", &["-e", "print qq(ready\\n); sleep 30"]).expect("spawn perl");
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::BufReader::new(output).read_line(&mut line);
            let _ = tx.send(line);
        });
        let line = rx.recv_timeout(Duration::from_secs(10));
        stop_stream(child);
        let _ = reader.join();
        assert_eq!(line.as_deref().map(str::trim), Ok("ready"));
    }

    // ── streaming nettop parser & rate delta ────────────────────────

    #[test]
    fn nettop_parses_cumulative_bytes_per_pid() {
        let text = "\
time,,bytes_in,bytes_out,
19:29:46.164657,apsd.357,363400,305841,
19:29:46.164658,mDNSResponder.407,93595431,55094516,
19:29:46.164659,com.apple.WebKi.27364,78373,985908,
";
        let map = parse_nettop(text);
        assert_eq!(map[&357], (363400, 305841));
        assert_eq!(map[&407], (93595431, 55094516));
        assert_eq!(map[&27364], (78373, 985908));
    }

    #[test]
    fn nettop_handles_comma_in_process_name_and_no_trailing_comma() {
        let text = "\
time,,bytes_in,bytes_out,
19:29:46.1,weird,name.42,100,200,
19:29:46.2,plain.43,50,75
";
        let map = parse_nettop(text);
        assert_eq!(map[&42], (100, 200));
        assert_eq!(map[&43], (50, 75));
    }

    #[test]
    fn nettop_skips_header_and_garbage() {
        let text = "\
time,,bytes_in,bytes_out,
not-a-row
19:29:46.1,nopid,100,200,
19:29:46.1,ok.7,x,200,
19:29:46.1,fine.9,1,2,
";
        let map = parse_nettop(text);
        assert_eq!(map.len(), 1);
        assert_eq!(map[&9], (1, 2));
    }

    #[test]
    fn nettop_stream_splits_repeated_headers_and_computes_deltas() {
        // Three streaming batches separated by repeated headers (matching
        // `nettop -P -J bytes_in,bytes_out -x -L 0 -s 2`), plus a blank-line
        // flush and a PID counter reset on batch 3.
        let stream = "\
time,,bytes_in,bytes_out,
10:00:00.1,curl.100,1000,500,
10:00:00.2,ssh.200,2000,1000,
time,,bytes_in,bytes_out,
10:00:02.1,curl.100,5000,1500,
10:00:02.2,ssh.200,2000,1000,
10:00:02.3,newproc.300,800,400,

time,,bytes_in,bytes_out,
10:00:04.1,curl.100,100,50,
10:00:04.2,newproc.300,2800,1400,
";
        // The whole stream arrives at once, as nettop writes into a pipe in
        // blocks: the times on its rows put the batches 2 seconds apart.
        let mut emitted = Vec::new();
        let batches = drive_nettop_stream(
            std::io::BufReader::new(Cursor::new(stream.as_bytes())),
            never_quiet,
            |rates| {
                emitted.push(rates);
                true
            },
        );

        assert_eq!(batches, 3);
        assert_eq!(emitted.len(), 3);
        // Batch 1 primes counters -> empty map.
        assert!(emitted[0].is_empty());

        // Batch 2 (dt = 2s): curl +4000/+1000 => 2000/500 B/s; ssh 0/0; newproc waits a round.
        assert!((emitted[1][&100].0 - 2000.0).abs() < 0.01);
        assert!((emitted[1][&100].1 - 500.0).abs() < 0.01);
        assert_eq!(emitted[1][&200], (0.0, 0.0));
        assert!(!emitted[1].contains_key(&300));

        // Batch 3 (dt = 2s): curl reset saturates to 0; newproc +2000/+1000 => 1000/500 B/s.
        assert_eq!(emitted[2][&100], (0.0, 0.0));
        assert!((emitted[2][&300].0 - 1000.0).abs() < 0.01);
        assert!((emitted[2][&300].1 - 500.0).abs() < 0.01);

        // Returning false from callback stops streaming immediately after batch 1.
        let stopped_after = drive_nettop_stream(
            std::io::BufReader::new(Cursor::new(stream.as_bytes())),
            never_quiet,
            |_| false,
        );
        assert_eq!(stopped_after, 1);
    }

    #[test]
    fn nettop_clock_reads_its_time_of_day() {
        assert_eq!(nettop_clock("00:00:00.0"), Some(0.));
        assert_eq!(nettop_clock("09:15:47.5"), Some(33_347.5));
        assert_eq!(nettop_clock("23:59:59"), Some(86_399.));
        assert_eq!(nettop_clock("time"), None);
        assert_eq!(nettop_clock("09:15"), None);
        assert_eq!(nettop_clock("09:15:47:1"), None);
        assert_eq!(nettop_clock("09:xx:47"), None);
    }

    #[test]
    fn nettop_rates_span_midnight_and_need_time_to_pass() {
        let batch = |bytes: u64| HashMap::from([(7u32, (bytes, 0u64))]);
        let mut delta = NettopRateDelta::default();
        assert_eq!(delta.update(batch(0), 86_399.), Some(HashMap::new()));
        // One second before midnight to one after: 2 seconds.
        assert_eq!(delta.update(batch(4000), 1.).unwrap()[&7], (2000., 0.));
        // A batch at the same time tells nothing, and the next is measured from it.
        assert_eq!(delta.update(batch(9000), 1.), None);
        assert_eq!(delta.update(batch(13_000), 3.).unwrap()[&7], (2000., 0.));
    }

    #[test]
    fn nettop_sample_split_by_a_pause_completes_the_previous_one() {
        let mut delta = NettopRateDelta::default();
        let _ = delta.update(HashMap::from([(1, (0, 0)), (2, (0, 0))]), 10.);
        // A sample split in two, the second part a few microseconds later:
        // only its first part is rated, the second completes its counters.
        let first = delta.update(HashMap::from([(1, (2000, 0))]), 12.);
        assert_eq!(first, Some(HashMap::from([(1, (1000., 0.))])));
        assert_eq!(
            delta.update(HashMap::from([(2, (4000, 0))]), 12.000_01),
            None
        );
        // The next sample is measured from the whole of it.
        let next = delta.update(HashMap::from([(1, (2000, 0)), (2, (6000, 0))]), 14.);
        assert_eq!(next, Some(HashMap::from([(1, (0., 0.)), (2, (1000., 0.))])));
    }

    /// Hands out `stream` a line per read, counting the reads in `read`.
    struct LineByLine {
        lines: std::collections::VecDeque<String>,
        read: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl std::io::Read for LineByLine {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let Some(line) = self.lines.pop_front() else {
                return Ok(0);
            };
            self.read.set(self.read.get() + 1);
            buf[..line.len()].copy_from_slice(line.as_bytes());
            Ok(line.len())
        }
    }

    type Rates = HashMap<u32, (f64, f64)>;

    /// Drives `stream` with output that pauses after the given lines,
    /// returning how many lines were read when each sample was rated.
    fn rate_with_pauses(stream: &str, pauses: &[usize]) -> (usize, Vec<(usize, Rates)>) {
        let read = std::rc::Rc::new(std::cell::Cell::new(0));
        let reader = LineByLine {
            lines: stream.split_inclusive('\n').map(String::from).collect(),
            read: read.clone(),
        };
        let mut rated = Vec::new();
        let batches = drive_nettop_stream(
            std::io::BufReader::new(reader),
            || pauses.contains(&read.get()),
            |rates| {
                rated.push((read.get(), rates));
                true
            },
        );
        (batches, rated)
    }

    #[test]
    fn nettop_sample_is_rated_once_its_output_pauses() {
        // nettop ends a sample with nothing, so without the pause each one would
        // wait a whole interval for the next header.
        let stream = "time,,bytes_in,bytes_out,\n10:00:00.1,curl.100,1000,0,\n\
                      time,,bytes_in,bytes_out,\n10:00:02.1,curl.100,5000,0,\n\
                      time,,bytes_in,bytes_out,\n";
        let (batches, rated) = rate_with_pauses(stream, &[2, 4]);
        assert_eq!(batches, 2);
        assert_eq!(
            rated,
            [
                (2, HashMap::new()),
                (4, HashMap::from([(100, (2000., 0.))]))
            ]
        );
    }

    #[test]
    fn nettop_sample_split_by_a_pause_is_rated_whole() {
        // A pause between two rows of one sample: the next sample is measured
        // against both of them.
        let stream = "time,,bytes_in,bytes_out,\n10:00:00.1,curl.100,1000,0,\n\
                      10:00:00.100001,ssh.200,0,0,\n\
                      time,,bytes_in,bytes_out,\n10:00:02.1,curl.100,5000,0,\n\
                      10:00:02.100001,ssh.200,400,0,\n";
        let (batches, rated) = rate_with_pauses(stream, &[2]);
        assert_eq!(batches, 3);
        assert_eq!(
            rated,
            [
                (2, HashMap::new()),
                (6, HashMap::from([(100, (2000., 0.)), (200, (200., 0.))]))
            ]
        );
    }

    #[test]
    fn quiet_output_is_one_with_nothing_to_read() {
        let (reader, terminal) = open_raw_pty().expect("pty");
        let mut quiet = quiet_for(&reader, Duration::from_millis(10));
        assert!(quiet());
        let mut terminal = std::fs::File::from(terminal);
        std::io::Write::write_all(&mut terminal, b"row\n").expect("write");
        assert!(!quiet());
    }

    #[test]
    fn nettop_rows_without_a_time_are_left_out() {
        let map =
            parse_nettop("time,,bytes_in,bytes_out,\nlater,ok.7,1,2,\n19:29:46.1,fine.9,3,4,\n");
        assert_eq!(map, HashMap::from([(9, (3, 4))]));
    }

    #[test]
    fn nettop_cap_top_rates_keeps_busiest_processes() {
        let mut rates = HashMap::new();
        for pid in 1..=(MAX_PROCS as u32 + 10) {
            rates.insert(pid, (pid as f64, 0.0));
        }
        let capped = cap_top_rates(rates);
        assert_eq!(capped.len(), MAX_PROCS);
        assert!(!capped.contains_key(&1));
        assert!(capped.contains_key(&(MAX_PROCS as u32 + 10)));
    }

    // ── macOS fallback attribution & lsof parser ────────────────────

    fn tick(name: &str, rx_rate: f64, tx_rate: f64) -> InterfaceTick {
        InterfaceTick {
            name: name.into(),
            is_up: true,
            rx_bytes: 0,
            tx_bytes: 0,
            rx_rate,
            tx_rate,
        }
    }

    fn conn_at(name: &str, pid: u32, proto: &str, state: &str, remote: &str) -> ConnectionDetail {
        ConnectionDetail {
            protocol: proto.into(),
            local_addr: "192.168.1.5:50000".into(),
            remote_addr: remote.into(),
            state: state.into(),
            pid: Some(pid),
            process_name: Some(name.into()),
            kernel_rtt_us: None,
            rx_bytes: None,
            tx_bytes: None,
        }
    }

    #[test]
    fn lsof_fields_group_into_one_connection_per_descriptor() {
        let text = "p10\ncnode\nf5\nPTCP\nn127.0.0.1:80->[::1]:9000\nTST=ESTABLISHED\n\
                    f6\nPUDP\nn*:5353\nf7\np11\ncssh\nf3\nPTCP\nn10.0.0.1:1->10.0.0.2:22\n";
        let found = parse_macos_lsof_connections(text);
        let summary: Vec<_> = found
            .iter()
            .map(|c| {
                (
                    c.pid,
                    c.process_name.as_deref().unwrap_or(""),
                    c.protocol.as_str(),
                    c.state.as_str(),
                    c.local_addr.as_str(),
                    c.remote_addr.as_str(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    Some(10),
                    "node",
                    "TCP",
                    "ESTABLISHED",
                    "127.0.0.1:80",
                    "::1]:9000"
                ),
                (Some(10), "node", "UDP", "", "*:5353", "*:*"),
                (Some(11), "ssh", "TCP", "", "10.0.0.1:1", "10.0.0.2:22"),
            ]
        );
        assert!(parse_macos_lsof_connections("").is_empty());
    }

    #[test]
    fn loopback_interfaces_excluded_from_pool() {
        let conns = vec![conn_at("curl", 1, "TCP", "ESTABLISHED", "1.1.1.1:443")];
        let net = [tick("en0", 1000.0, 500.0), tick("lo0", 9000.0, 9000.0)];
        let map = approx_from(&conns, &net);
        let (rx, tx) = map[&1];
        assert!((rx - 1000.0).abs() < 0.01);
        assert!((tx - 500.0).abs() < 0.01);
    }

    #[test]
    fn loopback_connections_excluded_from_counts() {
        let mut conns = vec![conn_at("curl", 1, "TCP", "ESTABLISHED", "1.1.1.1:443")];
        for _ in 0..8 {
            let mut c = conn_at("postgres", 2, "TCP", "ESTABLISHED", "127.0.0.1:5432");
            c.local_addr = "127.0.0.1:60000".into();
            conns.push(c);
        }
        let map = approx_from(&conns, &[tick("en0", 1000.0, 500.0)]);
        assert!((map[&1].0 - 1000.0).abs() < 0.01);
        assert!(!map.contains_key(&2));
    }

    #[test]
    fn connected_udp_counts_toward_attribution() {
        let conns = vec![
            conn_at("chrome", 1, "udp", "", "142.250.70.78:443"),
            conn_at("curl", 2, "TCP", "ESTABLISHED", "1.1.1.1:443"),
        ];
        let map = approx_from(&conns, &[tick("en0", 1000.0, 0.0)]);
        assert!((map[&1].0 - 500.0).abs() < 0.01);
        assert!((map[&2].0 - 500.0).abs() < 0.01);
    }

    #[test]
    fn unconnected_udp_does_not_count() {
        let conns = vec![
            conn_at("mDNSResponder", 1, "udp", "", "*:*"),
            conn_at("mDNSResponder", 2, "UDP", "UNCONN", "0.0.0.0:*"),
            conn_at("curl", 3, "TCP", "ESTABLISHED", "1.1.1.1:443"),
        ];
        let map = approx_from(&conns, &[tick("en0", 1000.0, 0.0)]);
        assert!(!map.contains_key(&1));
        assert!(!map.contains_key(&2));
        assert!((map[&3].0 - 1000.0).abs() < 0.01);
        assert!(approx_from(&[], &[tick("en0", 1000.0, 0.0)]).is_empty());
    }

    #[test]
    fn loopback_iface_names() {
        assert!(is_loopback_iface("lo"));
        assert!(is_loopback_iface("lo0"));
        assert!(is_loopback_iface("lo1"));
        assert!(!is_loopback_iface("local0"));
        assert!(!is_loopback_iface("en0"));
        assert!(!is_loopback_iface("eth0"));
    }

    #[test]
    fn loopback_addr_forms() {
        assert!(is_loopback_addr("127.0.0.1:5432"));
        assert!(is_loopback_addr("[::1]:443"));
        assert!(is_loopback_addr("::1]:50000"));
        assert!(!is_loopback_addr("1.1.1.1:443"));
        assert!(!is_loopback_addr("[2001:db8::1]:443"));
    }
}
