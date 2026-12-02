//! What macOS tells of a process. Run as root, it tells this of every process,
//! `kernel_task` among them; otherwise only of the caller's own.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::mem::{size_of, MaybeUninit};
use std::sync::OnceLock;

use super::Reading;

/// Fill `info` with `flavor` of `pid`; false when macOS refuses.
fn info<T>(pid: u32, flavor: c_int) -> Option<T> {
    let mut info = MaybeUninit::<T>::zeroed();
    let size = size_of::<T>() as c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`, and the
    // value is used only when it wrote all of them.
    let written = unsafe {
        libc::proc_pidinfo(
            pid as c_int,
            flavor,
            0,
            info.as_mut_ptr().cast::<c_void>(),
            size,
        )
    };
    // SAFETY: every byte was written, and all-zero is valid for these structs.
    (written == size).then(|| unsafe { info.assume_init() })
}

/// Text of a C string in a fixed array.
fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Nanoseconds in one unit of the CPU times macOS gives, as a fraction.
// libc keeps the timebase, deprecated in favour of the mach2 crate.
#[allow(deprecated)]
fn timebase() -> (u64, u64) {
    static TIMEBASE: OnceLock<(u64, u64)> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: fills the struct; it never fails on macOS.
        let ok = unsafe { libc::mach_timebase_info(&mut base) } == 0;
        if ok && base.denom != 0 {
            (u64::from(base.numer), u64::from(base.denom))
        } else {
            (1, 1)
        }
    })
}

/// The letter `ps` gives a process state.
pub fn state(status: u32) -> char {
    match status {
        1 => 'I',
        2 => 'R',
        3 => 'S',
        4 => 'T',
        5 => 'Z',
        _ => '?',
    }
}

fn user(uid: u32) -> String {
    let mut entry = MaybeUninit::<libc::passwd>::zeroed();
    let mut found = std::ptr::null_mut();
    let mut buffer = vec![0 as c_char; 4096];
    // SAFETY: getpwuid_r writes the entry and the strings it points to into
    // `buffer`, which outlives their use here.
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() {
        return uid.to_string();
    }
    // SAFETY: `found` points at `entry`, whose name is a C string in `buffer`.
    unsafe { CStr::from_ptr((*found).pw_name) }
        .to_string_lossy()
        .into_owned()
}

fn exe(pid: u32) -> Option<String> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath writes at most the buffer's length.
    let length =
        unsafe { libc::proc_pidpath(pid as c_int, path.as_mut_ptr().cast(), path.len() as u32) };
    (length > 0).then(|| String::from_utf8_lossy(&path[..length as usize]).into_owned())
}

fn cwd(pid: u32) -> Option<String> {
    let paths: libc::proc_vnodepathinfo = info(pid, libc::PROC_PIDVNODEPATHINFO)?;
    let path = paths.pvi_cdir.vip_path.as_flattened();
    Some(text(path)).filter(|path| !path.is_empty())
}

/// The arguments of `pid`, from `KERN_PROCARGS2`: their count, the
/// executable's path, padding, then the arguments, each ending with a zero.
fn cmd(pid: u32) -> Vec<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as c_int];
    let mut size: libc::size_t = 0;
    // SAFETY: asks only for the size of the arguments.
    let sized = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if sized != 0 || size == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u8; size];
    // SAFETY: sysctl writes at most `size` bytes and tells how many it wrote.
    let read = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return Vec::new();
    }
    buffer.truncate(size);
    arguments(&buffer)
}

/// The arguments in what `KERN_PROCARGS2` tells.
pub fn arguments(buffer: &[u8]) -> Vec<String> {
    let Some((count, rest)) = buffer.split_first_chunk::<4>() else {
        return Vec::new();
    };
    let count = i32::from_ne_bytes(*count).max(0) as usize;
    let rest = match rest.iter().position(|byte| *byte == 0) {
        Some(end) => &rest[end..],
        None => return Vec::new(),
    };
    let start = rest
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(rest.len());
    rest[start..]
        .split(|byte| *byte == 0)
        .take(count)
        .map(|argument| String::from_utf8_lossy(argument).into_owned())
        .collect()
}

/// Bytes `pid` read from and wrote to disks.
fn disk(pid: u32) -> (u64, u64) {
    let mut usage = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: proc_pid_rusage fills a struct of the flavor asked for.
    let status = unsafe {
        libc::proc_pid_rusage(
            pid as c_int,
            libc::RUSAGE_INFO_V2,
            usage.as_mut_ptr().cast::<libc::rusage_info_t>(),
        )
    };
    if status != 0 {
        return (0, 0);
    }
    // SAFETY: filled above.
    let usage = unsafe { usage.assume_init() };
    (usage.ri_diskio_bytesread, usage.ri_diskio_byteswritten)
}

/// Read `pid`, or nothing when macOS refuses or it is gone.
pub fn read(pid: u32) -> Option<Reading> {
    let all: libc::proc_taskallinfo = info(pid, libc::PROC_PIDTASKALLINFO)?;
    let (bsd, task) = (&all.pbsd, &all.ptinfo);
    let (numer, denom) = timebase();
    let ticks = u128::from(task.pti_total_user) + u128::from(task.pti_total_system);
    let name = match text(&bsd.pbi_name) {
        name if name.is_empty() => text(&bsd.pbi_comm),
        name => name,
    };
    let (disk_read, disk_written) = disk(pid);
    Some(Reading {
        pid,
        ppid: bsd.pbi_ppid,
        name,
        user: user(bsd.pbi_uid),
        state: state(bsd.pbi_status),
        cpu_ns: u64::try_from(ticks * u128::from(numer) / u128::from(denom)).unwrap_or(u64::MAX),
        resident: task.pti_resident_size,
        size: task.pti_virtual_size,
        threads: task.pti_threadnum.max(0) as u32,
        start_micros: bsd.pbi_start_tvsec * 1_000_000 + bsd.pbi_start_tvusec,
        disk_read,
        disk_written,
        exe: exe(pid),
        cwd: cwd(pid),
        cmd: cmd(pid),
    })
}
