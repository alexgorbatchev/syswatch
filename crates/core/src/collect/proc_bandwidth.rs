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
//! (no sudo) without paying the per-poll respawn cost of `-L 1`. If `nettop`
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
                if let Some(mut child) = guard.take() {
                    let _ = child.kill();
                    let _ = child.wait();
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

        let Ok(mut child) = spawned else {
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

        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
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
        let batches = drive_nettop_stream(BufReader::new(stdout), |rates| {
            if result_tx.send((rates, false)).is_err() {
                disconnected = true;
                false
            } else {
                !is_stopped(&stop)
            }
        });

        // Reap the child if Drop has not already taken it.
        if let Ok(mut slot) = child_slot.lock() {
            if let Some(mut c) = slot.take() {
                let _ = c.kill();
                let _ = c.wait();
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

/// Spawn a long-running child whose stdout is read as a stream.
///
/// Stdin is a pipe that the returned `Child` keeps open until it is dropped.
/// `nettop` watches stdin for keystrokes even in logging mode: on `/dev/null`
/// the descriptor is permanently readable at end of file and nettop spins on
/// it, measured at about 1.4 cores on an M4 Pro, against under 2% of one core
/// with an open pipe and the same sample cadence and counters.
#[cfg(any(target_os = "macos", test))]
fn spawn_stream(program: &str, args: &[&str]) -> std::io::Result<std::process::Child> {
    use std::process::{Command, Stdio};

    Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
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
/// each sample; blank lines and EOF also flush any pending batch. Into a pipe
/// it writes in blocks, so several samples arrive at once, many seconds after
/// they were taken: only the times on its rows tell how far apart they are.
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

#[cfg(any(target_os = "macos", test))]
impl NettopRateDelta {
    fn update(&mut self, cur: NettopCounters, at: f64) -> HashMap<u32, (f64, f64)> {
        let out = match self.prev.take() {
            Some((prev, prev_at)) => {
                // Past midnight the clock starts over.
                let dt = match at - prev_at {
                    dt if dt < 0. => dt + 86_400.,
                    dt => dt,
                };
                if dt <= 0. {
                    // Two batches at one time tell no rate.
                    self.prev = Some((cur, at));
                    return HashMap::new();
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
                cap_top_rates(rates)
            }
            None => HashMap::new(),
        };
        self.prev = Some((cur, at));
        out
    }
}

/// Drive a streaming `nettop` CSV reader, invoking `on_rates` after every
/// completed batch. Returning `false` from `on_rates` stops reading early.
/// Returns the number of batches processed.
#[cfg(any(target_os = "macos", test))]
fn drive_nettop_stream<R, FOut>(mut reader: R, mut on_rates: FOut) -> usize
where
    R: BufRead,
    FOut: FnMut(HashMap<u32, (f64, f64)>) -> bool,
{
    let mut acc = NettopBatchAccumulator::default();
    let mut delta = NettopRateDelta::default();
    let mut line = String::new();
    let mut batches = 0usize;

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if let Some((counters, at)) = acc.push_line(&line) {
                    batches += 1;
                    if !on_rates(delta.update(counters, at)) {
                        return batches;
                    }
                }
            }
        }
    }

    if let Some((counters, at)) = acc.finish() {
        batches += 1;
        let _ = on_rates(delta.update(counters, at));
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
        let mut child = spawn_stream("sh", &["-c", script]).expect("spawn sh");
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("read");
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(line.trim(), "open");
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
        let batches = drive_nettop_stream(Cursor::new(stream.as_bytes()), |rates| {
            emitted.push(rates);
            true
        });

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
        let stopped_after = drive_nettop_stream(Cursor::new(stream.as_bytes()), |_| false);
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
        assert!(delta.update(batch(0), 86_399.).is_empty());
        // One second before midnight to one after: 2 seconds.
        assert_eq!(delta.update(batch(4000), 1.)[&7], (2000., 0.));
        // A batch at the same time tells nothing, and the next is measured from it.
        assert!(delta.update(batch(9000), 1.).is_empty());
        assert_eq!(delta.update(batch(13_000), 3.)[&7], (2000., 0.));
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
