//! Optional, same-account annotations joined to processes in the current sample.
use std::collections::HashMap;

use super::{ProcTick, Workload};

#[cfg(any(target_os = "linux", target_os = "macos"))]
const DIRECTORY: &str = ".cache/syswatch/workloads";
const LIMIT: usize = 256;
const BYTES: usize = 4096;

#[derive(serde::Deserialize)]
struct Note {
    version: u8,
    id: String,
    title: String,
    project: Option<String>,
    pid: u32,
    start: u64,
    boot_id: Option<String>,
    cgroup: Option<String>,
}

impl Note {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > BYTES {
            return None;
        }
        let mut note: Self = serde_json::from_slice(bytes).ok()?;
        if note.version != 1
            || !valid_id(&note.id)
            || note.pid == 0
            || note.start == 0
            || note.title.trim().is_empty()
            || note.title.len() > 160
            || note.project.as_ref().is_some_and(|name| name.len() > 160)
            || note
                .cgroup
                .as_ref()
                .is_some_and(|path| !path.starts_with('/') || path == "/" || path.ends_with('/'))
        {
            return None;
        }
        note.project = note.project.filter(|name| !name.trim().is_empty());
        Some(note)
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// A scan has one account, one set of notes, and one view of OS identities.
pub(crate) struct Scan<'a> {
    uid: u32,
    notes: Vec<&'a Note>,
    anchors: HashMap<u32, Vec<usize>>,
    groups: HashMap<&'a str, Vec<usize>>,
    seen: HashMap<u32, Seen>,
    verified: Vec<bool>,
    has_ancestry: bool,
}

struct Seen {
    start: u64,
    candidates: Vec<usize>,
}

impl<'a> Scan<'a> {
    fn new(notes: &'a [Note], uid: u32, boot_id: Option<&str>) -> Option<Self> {
        let notes: Vec<_> = notes
            .iter()
            .filter(|note| note.boot_id.as_deref() == boot_id)
            .filter(|note| boot_id.is_some() || note.cgroup.is_none())
            .collect();
        if notes.is_empty() {
            return None;
        }
        let mut anchors = HashMap::<_, Vec<_>>::new();
        let mut groups = HashMap::<_, Vec<_>>::new();
        for (i, note) in notes.iter().enumerate() {
            anchors.entry(note.pid).or_default().push(i);
            if let Some(group) = note.cgroup.as_deref() {
                groups.entry(group).or_default().push(i);
            }
        }
        Some(Self {
            uid,
            verified: vec![false; notes.len()],
            has_ancestry: notes.iter().any(|note| note.cgroup.is_none()),
            notes,
            anchors,
            groups,
            seen: HashMap::new(),
        })
    }

    #[cfg(target_os = "macos")]
    pub(super) fn needs_identity(&self, pid: u32, uid: Option<u32>) -> bool {
        uid == Some(self.uid) && self.anchors.contains_key(&pid)
    }

    pub(crate) fn observe(
        &mut self,
        pid: u32,
        uid: Option<u32>,
        start: u64,
        identity: Option<u64>,
        cgroups: Option<&str>,
    ) {
        if uid != Some(self.uid) {
            return;
        }
        let mut candidates = Vec::new();
        if !self.groups.is_empty() {
            let mut group =
                cgroups.and_then(|text| text.lines().find_map(|line| line.strip_prefix("0::")));
            while let Some(path) = group.filter(|path| !path.is_empty()) {
                if let Some(matches) = self.groups.get(path) {
                    candidates.extend_from_slice(matches);
                }
                group = path.rsplit_once('/').map(|(parent, _)| parent);
            }
        }
        if let Some(anchors) = self.anchors.get(&pid) {
            for &i in anchors {
                let note = self.notes[i];
                if Some(note.start) == identity
                    && (note.cgroup.is_none() || candidates.contains(&i))
                {
                    self.verified[i] = true;
                    if note.cgroup.is_none() {
                        candidates.insert(0, i);
                    }
                }
            }
        }
        if self.has_ancestry || !candidates.is_empty() {
            self.seen.insert(pid, Seen { start, candidates });
        }
    }

    pub(crate) fn finish(self, procs: &[ProcTick]) -> Vec<Workload> {
        if !self.verified.iter().any(|&verified| verified) {
            return Vec::new();
        }
        let has_verified_ancestry = self
            .notes
            .iter()
            .zip(&self.verified)
            .any(|(note, &verified)| verified && note.cgroup.is_none());
        let parents: HashMap<_, _> = if has_verified_ancestry {
            procs.iter().map(|p| (p.pid, p.ppid)).collect()
        } else {
            HashMap::new()
        };
        let mut found = HashMap::new();
        let mut members = vec![Vec::new(); self.notes.len()];
        let mut visited = Vec::new();
        for p in procs {
            let direct = self
                .seen
                .get(&p.pid)
                .and_then(|seen| seen.candidates.iter().copied().find(|&i| self.verified[i]));
            if let Some(i) = direct {
                members[i].push(p.pid);
                continue;
            }
            if !has_verified_ancestry {
                continue;
            }
            let mut pid = p.pid;
            let chosen = loop {
                if let Some(&chosen) = found.get(&pid) {
                    break chosen;
                }
                let Some(seen) = self.seen.get(&pid) else {
                    break None;
                };
                if let Some(&index) = seen
                    .candidates
                    .iter()
                    .find(|&&i| self.verified[i] && self.notes[i].cgroup.is_none())
                {
                    break Some(index);
                }
                found.insert(pid, None);
                visited.push(pid);
                let Some(&parent) = parents.get(&pid) else {
                    break None;
                };
                if self.seen.get(&parent).is_none_or(|p| p.start > seen.start) {
                    break None;
                }
                pid = parent;
            };
            found.insert(p.pid, chosen);
            for pid in visited.drain(..) {
                found.insert(pid, chosen);
            }
            if let Some(i) = chosen {
                members[i].push(p.pid);
            }
        }
        self.notes
            .into_iter()
            .zip(members)
            .filter(|(_, pids)| !pids.is_empty())
            .map(|(note, pids)| Workload {
                id: note.id.clone(),
                title: note.title.clone(),
                project: note.project.clone(),
                pids,
            })
            .collect()
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod local {
    use std::fs::{self, OpenOptions};
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;
    use std::time::Duration;

    use super::{Note, Scan, BYTES, DIRECTORY, LIMIT};

    #[derive(Default)]
    pub(crate) struct Annotations {
        directory: Option<(u64, u64, i64, i64)>,
        boot: Option<String>,
        notes: Vec<Note>,
    }

    impl Annotations {
        pub(crate) fn scan(&mut self, home: Option<&str>) -> Option<Scan<'_>> {
            // SAFETY: geteuid takes no arguments and has no preconditions.
            let uid = unsafe { libc::geteuid() };
            self.refresh(home.map(Path::new), uid);
            #[cfg(target_os = "linux")]
            let boot = Some(self.boot.as_deref()?);
            #[cfg(target_os = "macos")]
            let boot = self.boot.as_deref();
            Scan::new(&self.notes, uid, boot)
        }

        fn refresh(&mut self, home: Option<&Path>, uid: u32) {
            let path = home.map(|home| home.join(DIRECTORY));
            let metadata = path
                .as_deref()
                .and_then(|path| fs::symlink_metadata(path).ok())
                .filter(|meta| meta.is_dir() && meta.uid() == uid && meta.mode() & 0o022 == 0);
            let changed = metadata
                .as_ref()
                .map(|meta| (meta.dev(), meta.ino(), meta.mtime(), meta.mtime_nsec()));
            // Several atomic writes may share one filesystem clock tick.
            // Only reuse entries after the directory's timestamp has settled.
            if changed == self.directory
                && metadata.as_ref().is_none_or(|meta| {
                    meta.modified()
                        .ok()
                        .and_then(|time| time.elapsed().ok())
                        .is_some_and(|age| age >= Duration::from_secs(1))
                })
            {
                return;
            }
            self.notes.clear();
            let Some(path) = path.filter(|_| changed.is_some()) else {
                self.directory = None;
                return;
            };
            let Ok(entries) = fs::read_dir(path) else {
                return;
            };
            self.directory = changed;
            self.notes = entries
                .take(LIMIT)
                .filter_map(Result::ok)
                .filter_map(|entry| read(&entry.path(), uid))
                .collect();
            self.notes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
            #[cfg(target_os = "linux")]
            if !self.notes.is_empty() && self.boot.is_none() {
                self.boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")
                    .ok()
                    .map(|boot| boot.trim().to_owned());
            }
        }
    }

    fn read(path: &Path, uid: u32) -> Option<Note> {
        let stem = path.file_stem()?.to_str()?;
        if path.extension()? != "json" || !super::valid_id(stem) {
            return None;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file()
            || metadata.uid() != uid
            || metadata.mode() & 0o077 != 0
            || metadata.len() > BYTES as u64
        {
            return None;
        }
        let mut text = Vec::new();
        file.take(BYTES as u64 + 1).read_to_end(&mut text).ok()?;
        Note::parse(&text).filter(|note| note.id == stem)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn start_us(pid: u32, uid: Option<u32>, start: u64) -> Option<u64> {
        let pid = i32::try_from(pid).ok()?;
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: proc_pidinfo writes at most the supplied size to this buffer.
        let read = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if read != size {
            return None;
        }
        // SAFETY: the full structure was read.
        let info = unsafe { info.assume_init() };
        (info.pbi_start_tvsec == start && Some(info.pbi_uid) == uid)
            .then(|| start * 1_000_000 + info.pbi_start_tvusec)
    }
}

pub(crate) struct RemoteNotes(Vec<Note>);

impl RemoteNotes {
    pub(crate) fn parse<'a>(sections: impl Iterator<Item = (&'a str, &'a [u8])>) -> Self {
        let mut notes: Vec<_> = sections
            .take(LIMIT)
            .filter_map(|(id, bytes)| {
                // The section marker always writes one newline before itself.
                Note::parse(bytes.strip_suffix(b"\n").unwrap_or(bytes)).filter(|note| note.id == id)
            })
            .collect();
        notes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        notes.dedup_by(|a, b| a.id == b.id);
        Self(notes)
    }

    pub(crate) fn scan(&self, uid: Option<u32>, boot_id: Option<&str>) -> Option<Scan<'_>> {
        Scan::new(&self.0, uid?, Some(boot_id?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, pid: u32, start: u64, cgroup: Option<&str>) -> Note {
        Note {
            version: 1,
            id: id.into(),
            project: Some("Copper".into()),
            title: "Integration".into(),
            pid,
            start,
            boot_id: Some("boot".into()),
            cgroup: cgroup.map(str::to_owned),
        }
    }

    fn process(pid: u32, ppid: u32) -> ProcTick {
        ProcTick {
            pid,
            ppid,
            ..ProcTick::default()
        }
    }

    #[test]
    fn verified_workloads_partition_cgroup_members_and_same_user_descendants() {
        let notes = [
            note("unit", 10, 3, Some("/job")),
            note("ancestry", 20, 5, None),
            note("reused", 30, 7, Some("/old-unit")),
            note("moved", 40, 8, Some("/another-unit")),
        ];
        assert!(Scan::new(&notes, 7, Some("previous-boot")).is_none());
        let mut scan = Scan::new(&notes, 7, Some("boot")).unwrap();
        for (pid, uid, start, group) in [
            (10, 7, 3, "/job"),
            (11, 7, 4, "/job/nested"),
            (12, 7, 4, "/job-old"),
            (13, 7, 4, "/outside"),
            (14, 8, 4, "/job"),
            (20, 7, 5, "/shared"),
            (21, 7, 6, "/shared"),
            (22, 7, 7, "/shared"),
            (23, 8, 8, "/shared"),
            (24, 7, 9, "/shared"),
            (25, 7, 4, "/shared"),
            (30, 7, 9, "/old-unit"),
            (40, 7, 8, "/another-unit-new"),
            (41, 7, 9, "/another-unit"),
            (50, 7, 9, "/shared"),
            (51, 7, 9, "/shared"),
        ] {
            scan.observe(
                pid,
                Some(uid),
                start,
                Some(start),
                Some(&format!("0::{group}")),
            );
        }
        let processes = [
            process(10, 1),
            process(11, 1),
            process(12, 1),
            process(13, 10),
            process(14, 10),
            process(20, 1),
            process(21, 20),
            process(22, 21),
            process(23, 20),
            process(24, 23),
            process(25, 20),
            process(30, 1),
            process(40, 1),
            process(41, 40),
            process(50, 51),
            process(51, 50),
        ];
        let workloads = scan.finish(&processes);
        assert_eq!(workloads.len(), 2);
        assert_eq!(
            (&*workloads[0].id, workloads[0].pids.as_slice()),
            ("unit", &[10, 11][..])
        );
        assert_eq!(
            (&*workloads[1].id, workloads[1].pids.as_slice()),
            ("ancestry", &[20, 21, 22][..])
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn local_scan_refreshes_private_notes_after_atomic_publication_and_removal() {
        use std::fs::{self, OpenOptions};
        use std::io::Write;
        use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};

        let home = tempfile::tempdir().unwrap();
        let path = home.path().to_str().unwrap();
        let directory = home.path().join(DIRECTORY);
        let mut annotations = local::Annotations::default();
        assert!(annotations.scan(Some(path)).is_none());
        fs::create_dir_all(&directory).unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
        #[cfg(target_os = "linux")]
        let boot_id = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
        #[cfg(target_os = "linux")]
        let boot_id = Some(boot_id.trim());
        #[cfg(target_os = "macos")]
        let boot_id: Option<&str> = None;
        let write = |name: &std::path::Path, id: &str, mode| {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(mode)
                .open(name)
                .unwrap();
            write!(
                file,
                "{}",
                serde_json::json!({"version": 1, "id": id,
                "title": "Compile", "pid": 10, "start": 3, "boot_id": boot_id})
            )
            .unwrap();
        };
        let target = home.path().join("target.json");
        write(&target, "alias", 0o600);
        symlink(&target, directory.join("alias.json")).unwrap();
        let shared = directory.join("shared.json");
        write(&shared, "shared", 0o600);
        fs::set_permissions(shared, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(annotations.scan(Some(path)).is_none());

        let temporary = home.path().join("draft");
        let published = directory.join("live.json");
        write(&temporary, "live", 0o600);
        fs::rename(temporary, &published).unwrap();
        for _ in 0..2 {
            let mut scan = annotations.scan(Some(path)).unwrap();
            scan.observe(10, Some(scan.uid), 3, Some(3), None);
            let active = scan.finish(&[process(10, 1)]);
            assert_eq!(active.len(), 1);
            assert_eq!(active[0].id, "live");
        }
        fs::remove_file(published).unwrap();
        assert!(annotations.scan(Some(path)).is_none());
    }
}
