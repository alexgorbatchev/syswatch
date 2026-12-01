//! Native Linux per-process TCP bandwidth collection via `NETLINK_SOCK_DIAG`.
//!
//! Queries the kernel's `SOCK_DIAG_BY_FAMILY` netlink interface with
//! `INET_DIAG_INFO` for active IPv4 and IPv6 TCP sockets, reading cumulative
//! `tcpi_bytes_received` and `tcpi_bytes_sent` directly from `struct tcp_info`
//! without spawning `ss`.
//!
//! Socket inodes are mapped to PIDs through an `inode -> pid` cache backed by
//! `/proc/<pid>/fd` (top-level processes only, never `/proc/<pid>/task`).
//! Unowned inodes (e.g. root processes the current user cannot inspect) are
//! negatively cached so steady-state polling performs zero `/proc` scans when
//! no new sockets appear.
//!
//! Deltas are tracked per socket `(inode, cookie)` rather than per PID so a
//! closing connection never masks traffic on a process's remaining sockets,
//! and a newly opened connection's first-interval transfer is counted.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Instant;

use super::proc_bandwidth::cap_top_rates;
#[cfg(test)]
use super::proc_bandwidth::MAX_PROCS;

// Linux UAPI constants (<linux/netlink.h>, <linux/sock_diag.h>, <linux/inet_diag.h>).
const NETLINK_SOCK_DIAG: libc::c_int = 4;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 0x0001;
const NLM_F_DUMP: u16 = 0x0300;
const NLMSG_NOOP: u16 = 1;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const INET_DIAG_INFO: u16 = 2;
const IDIAG_EXT_INFO: u8 = 1 << (INET_DIAG_INFO - 1);
const NLA_TYPE_MASK: u16 = 0x3fff;

const NLMSG_HDR_LEN: usize = 16;
const INET_DIAG_REQ_LEN: usize = 56;
const INET_DIAG_MSG_LEN: usize = 72;
const NLA_HDR_LEN: usize = 4;

// Offsets inside Linux `struct tcp_info` (<linux/tcp.h>).
const TCPI_BYTES_ACKED_OFF: usize = 120;
const TCPI_BYTES_RECEIVED_OFF: usize = 128;
const TCPI_BYTES_SENT_OFF: usize = 200;

/// Active and closing TCP states that can carry data or final counters.
/// Excludes `TCP_TIME_WAIT` (6), `TCP_CLOSE` (7), and `TCP_LISTEN` (10).
const ACTIVE_TCP_STATES: u32 =
    (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 8) | (1 << 9) | (1 << 11);

/// Receive buffer size for netlink dump chunks (reused across polls).
const RECV_BUF_BYTES: usize = 64 * 1024;

/// Socket timeout so a stalled kernel read can never hang the worker thread.
const IO_TIMEOUT_US: libc::suseconds_t = 500_000;

/// Cumulative byte counters for one active TCP socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TcpSocketCounters {
    pub(crate) inode: u64,
    pub(crate) cookie: u64,
    pub(crate) bytes_received: u64,
    pub(crate) bytes_sent: u64,
    pub(crate) is_loopback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkStatus {
    More,
    Done,
}

/// Per-socket `(inode, cookie) -> (bytes_received, bytes_sent)` counters.
type SocketTotals = HashMap<(u64, u64), (u64, u64)>;

/// Stateful Linux per-process TCP bandwidth sampler.
pub(crate) struct LinuxBandwidthState {
    sock: Option<NetlinkSockDiag>,
    cache: InodePidCache,
    /// Previous per-socket snapshot and its timestamp.
    prev: Option<(SocketTotals, Instant)>,
}

impl Default for LinuxBandwidthState {
    fn default() -> Self {
        Self {
            sock: None,
            cache: InodePidCache::new("/proc"),
            prev: None,
        }
    }
}

impl LinuxBandwidthState {
    /// Sample current per-PID TCP `(rx_rate, tx_rate)` in bytes/sec.
    ///
    /// Returns `None` if opening or querying `NETLINK_SOCK_DIAG` fails; the
    /// first successful call primes per-socket baselines and returns an empty
    /// map so lifetime socket totals are never reported as a spike.
    pub(crate) fn sample(&mut self) -> Option<HashMap<u32, (f64, f64)>> {
        if self.sock.is_none() {
            match NetlinkSockDiag::open() {
                Ok(sock) => self.sock = Some(sock),
                Err(_) => {
                    self.prev = None;
                    return None;
                }
            }
        }
        let sockets = match self.sock.as_mut()?.dump_tcp() {
            Ok(sockets) => sockets,
            Err(_) => {
                // Reopen on next tick and re-prime so a gap cannot inflate deltas.
                self.sock = None;
                self.prev = None;
                return None;
            }
        };

        let non_loopback_inodes: Vec<u64> = sockets
            .iter()
            .filter(|s| !s.is_loopback)
            .map(|s| s.inode)
            .collect();
        let pid_map = self.cache.resolve(&non_loopback_inodes);
        Some(delta_rates(
            &sockets,
            pid_map,
            &mut self.prev,
            Instant::now(),
        ))
    }
}

/// Persistent `NETLINK_SOCK_DIAG` socket with a reusable receive buffer.
pub(crate) struct NetlinkSockDiag {
    fd: OwnedFd,
    seq: u32,
    buf: Vec<u8>,
}

impl NetlinkSockDiag {
    pub(crate) fn open() -> io::Result<Self> {
        // SAFETY: `socket` with standard Linux netlink arguments returns either
        // a valid owned descriptor or -1 on error.
        let raw = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
                NETLINK_SOCK_DIAG,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a newly created non-negative file descriptor.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: IO_TIMEOUT_US,
        };
        for opt in [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO] {
            // SAFETY: `fd` is open and `tv` is a valid `libc::timeval`.
            let rc = unsafe {
                libc::setsockopt(
                    fd.as_raw_fd(),
                    libc::SOL_SOCKET,
                    opt,
                    (&tv as *const libc::timeval).cast(),
                    std::mem::size_of::<libc::timeval>() as libc::socklen_t,
                )
            };
            if rc < 0 {
                return Err(io::Error::last_os_error());
            }
        }

        Ok(Self {
            fd,
            seq: 1,
            buf: vec![0u8; RECV_BUF_BYTES],
        })
    }

    pub(crate) fn dump_tcp(&mut self) -> io::Result<Vec<TcpSocketCounters>> {
        let mut out = Vec::new();
        self.dump_family(libc::AF_INET as u8, &mut out)?;
        match self.dump_family(libc::AF_INET6 as u8, &mut out) {
            Ok(()) => {}
            Err(err)
                if matches!(
                    err.raw_os_error(),
                    Some(libc::EAFNOSUPPORT | libc::ENOENT | libc::EPROTONOSUPPORT)
                ) => {}
            Err(err) => return Err(err),
        }
        Ok(out)
    }

    fn dump_family(&mut self, family: u8, out: &mut Vec<TcpSocketCounters>) -> io::Result<()> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        let req = build_tcp_diag_request(family, seq);

        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;

        loop {
            // SAFETY: `fd` is open, `req` and `addr` are valid for the call.
            let sent = unsafe {
                libc::sendto(
                    self.fd.as_raw_fd(),
                    req.as_ptr().cast(),
                    req.len(),
                    0,
                    (&addr as *const libc::sockaddr_nl).cast(),
                    std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
                )
            };
            if sent < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            break;
        }

        loop {
            // SAFETY: `fd` is open and `self.buf` is writable for `self.buf.len()` bytes.
            let n = unsafe {
                libc::recv(
                    self.fd.as_raw_fd(),
                    self.buf.as_mut_ptr().cast(),
                    self.buf.len(),
                    0,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if n == 0 {
                return Ok(());
            }
            match parse_netlink_chunk(&self.buf[..n as usize], out) {
                Ok(ChunkStatus::Done) => return Ok(()),
                Ok(ChunkStatus::More) => {}
                Err(errno) => return Err(io::Error::from_raw_os_error(errno)),
            }
        }
    }
}

fn nlmsg_align(len: usize) -> usize {
    (len + 3) & !3
}

/// Build a `SOCK_DIAG_BY_FAMILY` dump request for active TCP sockets with `INET_DIAG_INFO`.
fn build_tcp_diag_request(family: u8, seq: u32) -> [u8; NLMSG_HDR_LEN + INET_DIAG_REQ_LEN] {
    let mut buf = [0u8; NLMSG_HDR_LEN + INET_DIAG_REQ_LEN];
    let total_len = buf.len() as u32;
    buf[0..4].copy_from_slice(&total_len.to_ne_bytes());
    buf[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    buf[6..8].copy_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
    buf[8..12].copy_from_slice(&seq.to_ne_bytes());
    buf[16] = family;
    buf[17] = libc::IPPROTO_TCP as u8;
    buf[18] = IDIAG_EXT_INFO;
    buf[20..24].copy_from_slice(&ACTIVE_TCP_STATES.to_ne_bytes());
    buf
}

fn parse_netlink_chunk(buf: &[u8], out: &mut Vec<TcpSocketCounters>) -> Result<ChunkStatus, i32> {
    let mut pos = 0usize;
    while pos + NLMSG_HDR_LEN <= buf.len() {
        let nlmsg_len = u32::from_ne_bytes(buf[pos..pos + 4].try_into().unwrap()) as usize;
        let nlmsg_type = u16::from_ne_bytes(buf[pos + 4..pos + 6].try_into().unwrap());
        if nlmsg_len < NLMSG_HDR_LEN || pos + nlmsg_len > buf.len() {
            break;
        }
        let payload = &buf[pos + NLMSG_HDR_LEN..pos + nlmsg_len];
        match nlmsg_type {
            NLMSG_NOOP => {}
            NLMSG_DONE => return Ok(ChunkStatus::Done),
            NLMSG_ERROR => {
                if payload.len() >= 4 {
                    let err = i32::from_ne_bytes(payload[0..4].try_into().unwrap());
                    if err != 0 {
                        return Err(err.unsigned_abs() as i32);
                    }
                }
            }
            SOCK_DIAG_BY_FAMILY => {
                if let Some(sock) = parse_inet_diag_msg(payload) {
                    out.push(sock);
                }
            }
            _ => {}
        }
        pos = pos.saturating_add(nlmsg_align(nlmsg_len));
    }
    Ok(ChunkStatus::More)
}

fn parse_inet_diag_msg(payload: &[u8]) -> Option<TcpSocketCounters> {
    if payload.len() < INET_DIAG_MSG_LEN {
        return None;
    }
    let family = payload[0];
    let src: [u8; 16] = payload[8..24].try_into().ok()?;
    let dst: [u8; 16] = payload[24..40].try_into().ok()?;
    let cookie_lo = u32::from_ne_bytes(payload[44..48].try_into().ok()?);
    let cookie_hi = u32::from_ne_bytes(payload[48..52].try_into().ok()?);
    let cookie = u64::from(cookie_lo) | (u64::from(cookie_hi) << 32);
    let inode = u64::from(u32::from_ne_bytes(payload[68..72].try_into().ok()?));
    if inode == 0 {
        return None;
    }

    let (bytes_received, bytes_sent) = parse_diag_attrs(&payload[INET_DIAG_MSG_LEN..])?;
    let is_loopback = is_loopback_endpoint(family, &src) || is_loopback_endpoint(family, &dst);

    Some(TcpSocketCounters {
        inode,
        cookie,
        bytes_received,
        bytes_sent,
        is_loopback,
    })
}

fn parse_diag_attrs(attrs: &[u8]) -> Option<(u64, u64)> {
    let mut pos = 0usize;
    while pos + NLA_HDR_LEN <= attrs.len() {
        let nla_len = u16::from_ne_bytes(attrs[pos..pos + 2].try_into().ok()?) as usize;
        let nla_type = u16::from_ne_bytes(attrs[pos + 2..pos + 4].try_into().ok()?);
        if nla_len < NLA_HDR_LEN || pos + nla_len > attrs.len() {
            break;
        }
        if (nla_type & NLA_TYPE_MASK) == INET_DIAG_INFO {
            return parse_tcp_info_bytes(&attrs[pos + NLA_HDR_LEN..pos + nla_len]);
        }
        pos = pos.saturating_add(nlmsg_align(nla_len));
    }
    None
}

fn parse_tcp_info_bytes(info: &[u8]) -> Option<(u64, u64)> {
    if info.len() >= TCPI_BYTES_SENT_OFF + 8 {
        let rx = u64::from_ne_bytes(
            info[TCPI_BYTES_RECEIVED_OFF..TCPI_BYTES_RECEIVED_OFF + 8]
                .try_into()
                .ok()?,
        );
        let tx = u64::from_ne_bytes(
            info[TCPI_BYTES_SENT_OFF..TCPI_BYTES_SENT_OFF + 8]
                .try_into()
                .ok()?,
        );
        return Some((rx, tx));
    }
    if info.len() >= TCPI_BYTES_RECEIVED_OFF + 8 {
        let tx = u64::from_ne_bytes(
            info[TCPI_BYTES_ACKED_OFF..TCPI_BYTES_ACKED_OFF + 8]
                .try_into()
                .ok()?,
        );
        let rx = u64::from_ne_bytes(
            info[TCPI_BYTES_RECEIVED_OFF..TCPI_BYTES_RECEIVED_OFF + 8]
                .try_into()
                .ok()?,
        );
        return Some((rx, tx));
    }
    None
}

fn is_loopback_endpoint(family: u8, bytes: &[u8; 16]) -> bool {
    if family == libc::AF_INET as u8 {
        Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]).is_loopback()
    } else if family == libc::AF_INET6 as u8 {
        let addr = Ipv6Addr::from(*bytes);
        addr.is_loopback() || addr.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
    } else {
        false
    }
}

/// Cached `socket inode -> PID` resolver backed by `/proc/<pid>/fd`.
///
/// Rescans `/proc` only when an active socket inode has never been seen before.
/// Unowned inodes (e.g. root processes whose `/proc/<pid>/fd` is unreadable)
/// are negatively cached until the socket disappears.
pub(crate) struct InodePidCache {
    proc_root: PathBuf,
    inode_to_pid: HashMap<u64, u32>,
    unowned: HashSet<u64>,
    #[cfg(test)]
    scans: usize,
}

impl InodePidCache {
    pub(crate) fn new(proc_root: impl Into<PathBuf>) -> Self {
        Self {
            proc_root: proc_root.into(),
            inode_to_pid: HashMap::new(),
            unowned: HashSet::new(),
            #[cfg(test)]
            scans: 0,
        }
    }

    pub(crate) fn resolve(&mut self, active_inodes: &[u64]) -> &HashMap<u64, u32> {
        let needs_scan = active_inodes
            .iter()
            .any(|inode| !self.inode_to_pid.contains_key(inode) && !self.unowned.contains(inode));

        if needs_scan {
            let active: HashSet<u64> = active_inodes.iter().copied().collect();
            self.scan_proc(&active);
            self.inode_to_pid.retain(|inode, _| active.contains(inode));
            self.unowned.retain(|inode| active.contains(inode));
            for inode in &active {
                if !self.inode_to_pid.contains_key(inode) {
                    self.unowned.insert(*inode);
                }
            }
        } else if self.inode_to_pid.len() + self.unowned.len() > active_inodes.len() {
            let active: HashSet<u64> = active_inodes.iter().copied().collect();
            self.inode_to_pid.retain(|inode, _| active.contains(inode));
            self.unowned.retain(|inode| active.contains(inode));
        }

        &self.inode_to_pid
    }

    fn scan_proc(&mut self, needed: &HashSet<u64>) {
        #[cfg(test)]
        {
            self.scans += 1;
        }
        let Ok(entries) = std::fs::read_dir(&self.proc_root) else {
            return;
        };
        for entry in entries.flatten() {
            let Some(pid) = parse_pid_dir_name(&entry.file_name()) else {
                continue;
            };
            let fd_dir = entry.path().join("fd");
            let Ok(fds) = std::fs::read_dir(&fd_dir) else {
                continue;
            };
            for fd in fds.flatten() {
                let Ok(target) = std::fs::read_link(fd.path()) else {
                    continue;
                };
                if let Some(inode) = parse_socket_inode(target.as_os_str()) {
                    if needed.contains(&inode) {
                        self.inode_to_pid.insert(inode, pid);
                        self.unowned.remove(&inode);
                    }
                }
            }
        }
    }
}

fn parse_pid_dir_name(name: &OsStr) -> Option<u32> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn parse_socket_inode(target: &OsStr) -> Option<u64> {
    let rest = target
        .as_bytes()
        .strip_prefix(b"socket:[")?
        .strip_suffix(b"]")?;
    if rest.is_empty() || !rest.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(rest).ok()?.parse().ok()
}

/// Compute per-PID `(rx_rate, tx_rate)` from per-socket cumulative counters.
///
/// The first call primes `prev` and returns an empty map. Subsequent calls
/// delta each socket by `(inode, cookie)` so closing one socket never cancels
/// another socket's bytes on the same PID, and newly opened sockets report the
/// bytes transferred since the previous sample.
pub(crate) fn delta_rates(
    sockets: &[TcpSocketCounters],
    pid_map: &HashMap<u64, u32>,
    prev: &mut Option<(SocketTotals, Instant)>,
    now: Instant,
) -> HashMap<u32, (f64, f64)> {
    let mut cur: SocketTotals = HashMap::new();
    for s in sockets {
        if s.is_loopback {
            continue;
        }
        cur.insert((s.inode, s.cookie), (s.bytes_received, s.bytes_sent));
    }

    let Some((prev_map, prev_at)) = prev.replace((cur, now)) else {
        return HashMap::new();
    };
    let dt = now.duration_since(prev_at).as_secs_f64().max(0.001);

    let mut by_pid: HashMap<u32, (u64, u64)> = HashMap::new();
    for s in sockets {
        if s.is_loopback {
            continue;
        }
        let Some(&pid) = pid_map.get(&s.inode) else {
            continue;
        };
        let (prx, ptx) = prev_map
            .get(&(s.inode, s.cookie))
            .copied()
            .unwrap_or((0, 0));
        let drx = s.bytes_received.saturating_sub(prx);
        let dtx = s.bytes_sent.saturating_sub(ptx);
        let entry = by_pid.entry(pid).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(drx);
        entry.1 = entry.1.saturating_add(dtx);
    }

    cap_top_rates(
        by_pid
            .into_iter()
            .map(|(pid, (rx, tx))| (pid, (rx as f64 / dt, tx as f64 / dt)))
            .collect(),
    )
}

/// Helper for tests: read `/proc/self/fd/<fd>` socket inode.
#[cfg(test)]
fn socket_inode_for_fd(fd: i32) -> Option<u64> {
    let target =
        std::fs::read_link(std::path::Path::new("/proc/self/fd").join(fd.to_string())).ok()?;
    parse_socket_inode(target.as_os_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::symlink;
    use std::time::Duration;

    fn make_diag_packet(
        family: u8,
        src: [u8; 16],
        dst: [u8; 16],
        cookie: u64,
        inode: u32,
        tcp_info_payload: Option<&[u8]>,
    ) -> Vec<u8> {
        let attr_total = tcp_info_payload
            .map(|p| nlmsg_align(NLA_HDR_LEN + p.len()))
            .unwrap_or(0);
        let msg_len = NLMSG_HDR_LEN + INET_DIAG_MSG_LEN + attr_total;
        let mut buf = vec![0u8; nlmsg_align(msg_len)];
        buf[0..4].copy_from_slice(&(msg_len as u32).to_ne_bytes());
        buf[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
        let p = &mut buf[NLMSG_HDR_LEN..];
        p[0] = family;
        p[8..24].copy_from_slice(&src);
        p[24..40].copy_from_slice(&dst);
        p[44..48].copy_from_slice(&(cookie as u32).to_ne_bytes());
        p[48..52].copy_from_slice(&((cookie >> 32) as u32).to_ne_bytes());
        p[68..72].copy_from_slice(&inode.to_ne_bytes());
        if let Some(info) = tcp_info_payload {
            let nla_len = (NLA_HDR_LEN + info.len()) as u16;
            let a = &mut p[INET_DIAG_MSG_LEN..];
            a[0..2].copy_from_slice(&nla_len.to_ne_bytes());
            a[2..4].copy_from_slice(&INET_DIAG_INFO.to_ne_bytes());
            a[4..4 + info.len()].copy_from_slice(info);
        }
        buf
    }

    fn make_tcp_info(len: usize, acked: u64, received: u64, sent: u64) -> Vec<u8> {
        let mut info = vec![0u8; len];
        if len >= TCPI_BYTES_ACKED_OFF + 8 {
            info[TCPI_BYTES_ACKED_OFF..TCPI_BYTES_ACKED_OFF + 8]
                .copy_from_slice(&acked.to_ne_bytes());
        }
        if len >= TCPI_BYTES_RECEIVED_OFF + 8 {
            info[TCPI_BYTES_RECEIVED_OFF..TCPI_BYTES_RECEIVED_OFF + 8]
                .copy_from_slice(&received.to_ne_bytes());
        }
        if len >= TCPI_BYTES_SENT_OFF + 8 {
            info[TCPI_BYTES_SENT_OFF..TCPI_BYTES_SENT_OFF + 8].copy_from_slice(&sent.to_ne_bytes());
        }
        info
    }

    fn make_done_packet() -> Vec<u8> {
        let mut buf = vec![0u8; NLMSG_HDR_LEN];
        buf[0..4].copy_from_slice(&(NLMSG_HDR_LEN as u32).to_ne_bytes());
        buf[4..6].copy_from_slice(&NLMSG_DONE.to_ne_bytes());
        buf
    }

    fn ipv4_slot(ip: [u8; 4]) -> [u8; 16] {
        let mut slot = [0u8; 16];
        slot[0..4].copy_from_slice(&ip);
        slot
    }

    #[test]
    fn parses_ipv4_ipv6_loopback_and_tcp_info_variants() {
        let full_info = make_tcp_info(248, 900, 4200, 1500);
        let legacy_info = make_tcp_info(136, 777, 888, 0);
        let short_info = vec![0u8; 64];

        let mut chunk = Vec::new();
        // Normal IPv4 non-loopback with full tcp_info.
        chunk.extend(make_diag_packet(
            libc::AF_INET as u8,
            ipv4_slot([192, 168, 1, 10]),
            ipv4_slot([1, 1, 1, 1]),
            0xdead_beef_0000_0001,
            1001,
            Some(&full_info),
        ));
        // IPv4 loopback.
        chunk.extend(make_diag_packet(
            libc::AF_INET as u8,
            ipv4_slot([127, 0, 0, 1]),
            ipv4_slot([127, 0, 0, 1]),
            2,
            1002,
            Some(&legacy_info),
        ));
        // IPv4-mapped IPv6 loopback (::ffff:127.0.0.1).
        let mapped_lo = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x7f00, 0x0001).octets();
        let remote_v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).octets();
        chunk.extend(make_diag_packet(
            libc::AF_INET6 as u8,
            mapped_lo,
            remote_v6,
            3,
            1003,
            Some(&full_info),
        ));
        // Pure IPv6 non-loopback.
        let local_v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 2).octets();
        chunk.extend(make_diag_packet(
            libc::AF_INET6 as u8,
            local_v6,
            remote_v6,
            4,
            1004,
            Some(&full_info),
        ));
        // Ignored: zero inode, truncated tcp_info, missing INET_DIAG_INFO.
        chunk.extend(make_diag_packet(
            libc::AF_INET as u8,
            ipv4_slot([10, 0, 0, 1]),
            ipv4_slot([1, 1, 1, 1]),
            5,
            0,
            Some(&full_info),
        ));
        chunk.extend(make_diag_packet(
            libc::AF_INET as u8,
            ipv4_slot([10, 0, 0, 1]),
            ipv4_slot([1, 1, 1, 1]),
            6,
            1006,
            Some(&short_info),
        ));
        chunk.extend(make_diag_packet(
            libc::AF_INET as u8,
            ipv4_slot([10, 0, 0, 1]),
            ipv4_slot([1, 1, 1, 1]),
            7,
            1007,
            None,
        ));
        chunk.extend(make_done_packet());

        let mut out = Vec::new();
        let status = parse_netlink_chunk(&chunk, &mut out).expect("valid chunk");
        assert_eq!(status, ChunkStatus::Done);
        assert_eq!(out.len(), 4);

        assert_eq!(
            out[0],
            TcpSocketCounters {
                inode: 1001,
                cookie: 0xdead_beef_0000_0001,
                bytes_received: 4200,
                bytes_sent: 1500,
                is_loopback: false,
            }
        );
        assert_eq!(
            out[1],
            TcpSocketCounters {
                inode: 1002,
                cookie: 2,
                bytes_received: 888,
                bytes_sent: 777, // fell back to tcpi_bytes_acked
                is_loopback: true,
            }
        );
        assert!(out[2].is_loopback);
        assert!(!out[3].is_loopback);
    }

    #[test]
    fn parse_netlink_chunk_handles_noop_ack_error_and_truncation() {
        // NLMSG_NOOP + NLMSG_ERROR(0) ACK -> More
        let mut ok_chunk = vec![0u8; NLMSG_HDR_LEN + NLMSG_HDR_LEN + 4];
        ok_chunk[0..4].copy_from_slice(&(NLMSG_HDR_LEN as u32).to_ne_bytes());
        ok_chunk[4..6].copy_from_slice(&NLMSG_NOOP.to_ne_bytes());
        let off = NLMSG_HDR_LEN;
        ok_chunk[off..off + 4].copy_from_slice(&((NLMSG_HDR_LEN + 4) as u32).to_ne_bytes());
        ok_chunk[off + 4..off + 6].copy_from_slice(&NLMSG_ERROR.to_ne_bytes());
        let mut out = Vec::new();
        assert_eq!(
            parse_netlink_chunk(&ok_chunk, &mut out),
            Ok(ChunkStatus::More)
        );
        assert!(out.is_empty());

        // NLMSG_ERROR(-EPERM) -> Err(EPERM)
        let mut err_chunk = vec![0u8; NLMSG_HDR_LEN + 4];
        err_chunk[0..4].copy_from_slice(&((NLMSG_HDR_LEN + 4) as u32).to_ne_bytes());
        err_chunk[4..6].copy_from_slice(&NLMSG_ERROR.to_ne_bytes());
        err_chunk[NLMSG_HDR_LEN..NLMSG_HDR_LEN + 4].copy_from_slice(&(-libc::EPERM).to_ne_bytes());
        assert_eq!(parse_netlink_chunk(&err_chunk, &mut out), Err(libc::EPERM));

        // Truncated header / bogus length stops cleanly.
        let bad_len = vec![0u8; NLMSG_HDR_LEN];
        assert_eq!(
            parse_netlink_chunk(&bad_len, &mut out),
            Ok(ChunkStatus::More)
        );
        assert!(!is_loopback_endpoint(libc::AF_UNIX as u8, &[0; 16]));
    }

    #[test]
    fn inode_cache_skips_rescan_when_steady_and_negative_caches_unowned() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fd_dir = dir.path().join("4242").join("fd");
        std::fs::create_dir_all(&fd_dir).unwrap();
        symlink("socket:[111]", fd_dir.join("3")).unwrap();
        symlink("pipe:[999]", fd_dir.join("4")).unwrap();
        // Non-PID entry in /proc is ignored.
        std::fs::create_dir_all(dir.path().join("self")).unwrap();

        let mut cache = InodePidCache::new(dir.path());

        // First call sees inode 111 (owned) and 222 (unowned, e.g. root).
        let map = cache.resolve(&[111, 222]);
        assert_eq!(map.get(&111), Some(&4242));
        assert_eq!(map.get(&222), None);
        assert_eq!(cache.scans, 1);

        // Steady-state call with the exact same inodes must not rescan /proc,
        // even though 222 is unowned.
        let map = cache.resolve(&[111, 222]);
        assert_eq!(map.get(&111), Some(&4242));
        assert_eq!(cache.scans, 1);

        // Closing socket 222 prunes it without triggering a rescan.
        let map = cache.resolve(&[111]);
        assert_eq!(map.get(&111), Some(&4242));
        assert_eq!(cache.scans, 1);
        assert!(cache.unowned.is_empty());

        // A brand-new socket triggers one rescan and picks up its PID.
        symlink("socket:[333]", fd_dir.join("5")).unwrap();
        let map = cache.resolve(&[111, 333]);
        assert_eq!(map.get(&333), Some(&4242));
        assert_eq!(cache.scans, 2);
    }

    #[test]
    fn delta_rates_tracks_per_socket_and_handles_close_and_new_sockets() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(2);
        let t2 = t1 + Duration::from_secs(2);
        let pid_map = HashMap::from([(10, 500), (20, 500), (30, 500), (40, 600)]);
        let mut prev = None;

        // First sample primes baselines without emitting lifetime totals.
        let s0 = vec![
            TcpSocketCounters {
                inode: 10,
                cookie: 1,
                bytes_received: 1_000,
                bytes_sent: 500,
                is_loopback: false,
            },
            TcpSocketCounters {
                inode: 20,
                cookie: 2,
                bytes_received: 5_000,
                bytes_sent: 2_000,
                is_loopback: false,
            },
            // Loopback must be ignored completely.
            TcpSocketCounters {
                inode: 40,
                cookie: 4,
                bytes_received: 999_999,
                bytes_sent: 999_999,
                is_loopback: true,
            },
        ];
        assert!(delta_rates(&s0, &pid_map, &mut prev, t0).is_empty());

        // Socket 20 closes while socket 10 transfers +2000 rx / +400 tx.
        // Per-socket tracking preserves socket 10's delta instead of letting
        // socket 20's disappearance zero out PID 500.
        let s1 = vec![TcpSocketCounters {
            inode: 10,
            cookie: 1,
            bytes_received: 3_000,
            bytes_sent: 900,
            is_loopback: false,
        }];
        let r1 = delta_rates(&s1, &pid_map, &mut prev, t1);
        assert_eq!(r1.len(), 1);
        assert!((r1[&500].0 - 1_000.0).abs() < 0.01);
        assert!((r1[&500].1 - 200.0).abs() < 0.01);

        // Brand-new socket 30 opens and transfers 4000 rx / 1000 tx before t2.
        let s2 = vec![
            TcpSocketCounters {
                inode: 10,
                cookie: 1,
                bytes_received: 3_000,
                bytes_sent: 900,
                is_loopback: false,
            },
            TcpSocketCounters {
                inode: 30,
                cookie: 3,
                bytes_received: 4_000,
                bytes_sent: 1_000,
                is_loopback: false,
            },
        ];
        let r2 = delta_rates(&s2, &pid_map, &mut prev, t2);
        assert!((r2[&500].0 - 2_000.0).abs() < 0.01);
        assert!((r2[&500].1 - 500.0).abs() < 0.01);
    }

    #[test]
    fn cap_top_rates_keeps_busiest_processes() {
        let mut rates = HashMap::new();
        for pid in 1..=(MAX_PROCS as u32 + 20) {
            rates.insert(pid, (pid as f64 * 10.0, 0.0));
        }
        let capped = cap_top_rates(rates);
        assert_eq!(capped.len(), MAX_PROCS);
        assert!(!capped.contains_key(&1));
        assert!(capped.contains_key(&(MAX_PROCS as u32 + 20)));
    }

    #[test]
    fn live_netlink_sock_diag_sees_real_tcp_socket_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).expect("connect loopback");
        let (mut server, _) = listener.accept().expect("accept loopback");

        let payload = vec![b'x'; 16 * 1024];
        client.write_all(&payload).expect("write payload");
        let mut received = vec![0u8; payload.len()];
        server.read_exact(&mut received).expect("read payload");

        let client_inode = socket_inode_for_fd(client.as_raw_fd()).expect("client socket inode");
        let server_inode = socket_inode_for_fd(server.as_raw_fd()).expect("server socket inode");

        let mut diag = NetlinkSockDiag::open().expect("open NETLINK_SOCK_DIAG");
        let sockets = diag.dump_tcp().expect("dump tcp sockets");

        let client_entry = sockets
            .iter()
            .find(|s| s.inode == client_inode)
            .expect("client socket present in sock_diag dump");
        let server_entry = sockets
            .iter()
            .find(|s| s.inode == server_inode)
            .expect("server socket present in sock_diag dump");

        assert!(client_entry.is_loopback);
        assert!(server_entry.is_loopback);
        assert!(client_entry.bytes_sent >= payload.len() as u64);
        assert!(server_entry.bytes_received >= payload.len() as u64);

        // Real /proc/<self>/fd cache resolves our own socket inode to our PID.
        let mut cache = InodePidCache::new("/proc");
        let pid_map = cache.resolve(&[client_inode, server_inode]);
        assert_eq!(pid_map.get(&client_inode), Some(&std::process::id()));
        assert_eq!(pid_map.get(&server_inode), Some(&std::process::id()));
    }

    #[test]
    fn linux_bandwidth_state_primes_and_samples_live() {
        let mut state = LinuxBandwidthState::default();
        // First call primes baselines and succeeds.
        let first = state.sample().expect("netlink sock_diag available");
        assert!(first.is_empty());
        // Second call produces a measured map (possibly empty if no non-loopback
        // sockets are owned by this process in the test environment).
        let second = state.sample().expect("second netlink sample");
        for (rx, tx) in second.values() {
            assert!(*rx >= 0.0 && *tx >= 0.0);
        }
    }
}
