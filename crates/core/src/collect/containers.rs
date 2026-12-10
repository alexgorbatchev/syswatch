//! Read-only Linux Docker attribution. Host cgroups and shims determine membership.
//! A local Docker engine, when accessible, supplies names for those verified IDs.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use std::{ffi::OsString, path::Path};

use super::{DockerMetadata, ProcTick};

/// One JSON array per line. Escape each field in Docker's formatter, before it
/// crosses a pipe or an SSH connection: Compose labels may contain newlines.
pub(crate) const DOCKER_FORMAT: &str = r#"[{{json .ID}},{{json .Names}},{{json .Image}},{{json (.Label "com.docker.compose.project")}},{{json (.Label "com.docker.compose.service")}}]"#;

#[derive(Default)]
pub(crate) struct MetadataCache {
    /// Mark each ID still present during a process refresh, including IDs that
    /// Docker could not look up. Stable workloads require no further queries.
    present: BTreeMap<String, bool>,
    entries: BTreeMap<String, DockerMetadata>,
    last_query: Option<Instant>,
    pending: bool,
}

impl MetadataCache {
    pub(crate) fn observe(&mut self, procs: &[ProcTick]) -> bool {
        self.observe_at(procs, Instant::now())
    }

    fn observe_at(&mut self, procs: &[ProcTick], now: Instant) -> bool {
        for seen in self.present.values_mut() {
            *seen = false;
        }
        for id in procs.iter().filter_map(|p| p.docker_container.as_deref()) {
            if let Some(seen) = self.present.get_mut(id) {
                *seen = true;
            } else if valid_id(id) {
                self.present.insert(id.to_owned(), true);
                self.pending = true;
            }
        }
        self.present.retain(|_, seen| *seen);
        self.entries.retain(|id, _| self.present.contains_key(id));
        if self.present.is_empty() {
            self.pending = false;
        }
        if self.pending
            && self
                .last_query
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(30))
        {
            self.pending = false;
            self.last_query = Some(now);
            return true;
        }
        false
    }

    pub(crate) fn update(&mut self, output: &str) {
        for line in output.lines() {
            let Ok([id, name, image, compose_project, compose_service]) =
                serde_json::from_str::<[String; 5]>(line)
            else {
                continue;
            };
            if self.present.contains_key(&id) {
                self.entries.insert(
                    id,
                    DockerMetadata {
                        name,
                        image,
                        compose_project,
                        compose_service,
                    },
                );
            }
        }
    }

    pub(crate) fn entries(&self) -> &BTreeMap<String, DockerMetadata> {
        &self.entries
    }

    #[cfg(target_os = "linux")]
    pub(super) fn refresh_local(&mut self, procs: &[ProcTick]) {
        use std::path::PathBuf;

        if !self.observe(procs) {
            return;
        }
        let configured = std::env::var("DOCKER_HOST")
            .ok()
            .and_then(|host| host.strip_prefix("unix://").map(PathBuf::from));
        let rootless =
            std::env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join("docker.sock"));
        let system = PathBuf::from("/var/run/docker.sock");
        self.query_sockets(
            [configured, rootless, Some(system)],
            std::ffi::OsStr::new("docker"),
        );
    }

    #[cfg(any(target_os = "linux", all(unix, test)))]
    fn query_sockets(
        &mut self,
        sockets: [Option<std::path::PathBuf>; 3],
        program: &std::ffi::OsStr,
    ) {
        use super::command::{limited_output, PERIODIC_TIMEOUT};
        use std::os::unix::fs::FileTypeExt as _;
        use std::process::Command;
        let until = Instant::now() + PERIODIC_TIMEOUT;
        let mut tried = Vec::new();
        for socket in sockets.into_iter().flatten() {
            if !socket.is_absolute()
                || tried.contains(&socket)
                || !socket
                    .metadata()
                    .is_ok_and(|meta| meta.file_type().is_socket())
            {
                continue;
            }
            let mut host = OsString::from("unix://");
            host.push(&socket);
            tried.push(socket);
            let mut docker = Command::new(program);
            docker
                .env_remove("DOCKER_CONTEXT")
                .env_remove("DOCKER_TLS_VERIFY")
                .env_remove("DOCKER_TLS")
                .arg("--host")
                .arg(host)
                .args(["ps", "--no-trunc", "--format", DOCKER_FORMAT]);
            let Some(remaining) = until.checked_duration_since(Instant::now()) else {
                break;
            };
            if let Some((status, text)) = limited_output(&mut docker, remaining, 256 * 1024) {
                if status.success() {
                    self.update(&text);
                }
            }
            if self.entries.len() == self.present.len() {
                break;
            }
        }
    }
}

/// The container a process of this machine runs in, from its cgroups where
/// they could be read.
#[cfg(target_os = "linux")]
pub(super) fn docker_container(
    cgroup: Option<&str>,
    exe: Option<&Path>,
    args: &[OsString],
) -> Option<String> {
    cgroup
        .and_then(from_cgroup)
        .or_else(|| from_shim(exe, args))
        .map(str::to_owned)
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// From a process's cgroups, wherever it runs.
pub(crate) fn from_cgroup(text: &str) -> Option<&str> {
    for line in text.lines() {
        let Some(path) = line.splitn(3, ':').nth(2) else {
            continue;
        };
        let mut previous = "";
        for part in path.split('/') {
            let id = part
                .strip_prefix("docker-")
                .and_then(|p| p.strip_suffix(".scope"));
            if let Some(id) = id.filter(|id| valid_id(id)) {
                return Some(id);
            }
            if previous == "docker" && valid_id(part) {
                return Some(part);
            }
            previous = part;
        }
    }
    None
}

/// From a shim's executable and arguments, wherever it runs.
pub(crate) fn from_shim<'a>(exe: Option<&Path>, args: &'a [OsString]) -> Option<&'a str> {
    // Linux can deny /proc/PID/exe for a root-owned shim while exposing argv.
    // In that case use argv[0], still requiring its exact executable basename,
    // Docker's namespace, and a complete container ID. A known exe wins.
    let executable = exe.or_else(|| args.first().map(Path::new))?;
    let name = executable.file_name()?.to_str()?;
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    if name != "containerd-shim" && !name.starts_with("containerd-shim-") {
        return None;
    }
    // Read OS argv, never search the flattened display command. containerd is
    // shared with other runtimes; only Docker's moby namespace qualifies.
    let mut namespace = None;
    let mut id = None;
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-namespace") => namespace = args.next().and_then(|arg| arg.to_str()),
            Some("-id") => id = args.next().and_then(|arg| arg.to_str()),
            _ => {}
        }
    }
    id.filter(|id| namespace == Some("moby") && valid_id(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::ProcTick;
    use std::time::{Duration, Instant};

    #[test]
    #[cfg(unix)]
    fn docker_metadata_uses_only_local_sockets_and_verified_ids() {
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};
        let dir = tempfile::Builder::new()
            .prefix("sw-docker-")
            .tempdir_in("/tmp")
            .unwrap();
        let socket = dir.path().join("docker.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        let cli = dir.path().join("docker");
        let id = "a".repeat(64);
        let output = serde_json::json!([id, "billing-db", "postgres:18", "", "db"]).to_string();
        let script = format!(
            r#"#!/bin/sh
test "$1" = --host || exit 1
test -S "${{2#unix://}}" || exit 1
test "$3 $4 $5" = "ps --no-trunc --format" || exit 1
test "$6" = '{DOCKER_FORMAT}' || exit 1
printf '%s\n' '{output}'
"#
        );
        std::fs::write(&cli, script).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut cache = MetadataCache::default();
        let member = ProcTick {
            docker_container: Some(id.clone()),
            ..ProcTick::default()
        };
        assert!(cache.observe(&[member]));
        cache.query_sockets([Some(cli.clone()), Some(socket), None], cli.as_os_str());
        assert_eq!(cache.entries()[&id].name, "billing-db");
    }

    #[test]
    fn docker_lookup_runs_only_for_new_members_and_coalesces_churn() {
        let process = |id: char| ProcTick {
            docker_container: Some(id.to_string().repeat(64)),
            ..Default::default()
        };
        let a = process('a');
        let b = process('b');
        let c = process('c');
        let now = Instant::now();
        let mut cache = MetadataCache::default();
        assert!(!cache.observe_at(&[ProcTick::default()], now));
        assert!(cache.observe_at(&[a.clone(), a.clone()], now));
        let row = |id: char| {
            serde_json::json!([
                id.to_string().repeat(64),
                "orders-db",
                "postgres:18",
                "orders",
                "db"
            ])
            .to_string()
        };
        cache.update(&[row('a'), row('b'), "invalid".into()].join("\n"));
        let id = "a".repeat(64);
        assert_eq!(cache.entries().len(), 1);
        assert_eq!(cache.entries()[&id].name, "orders-db");
        assert_eq!(cache.entries()[&id].image, "postgres:18");
        assert_eq!(cache.entries()[&id].compose_project, "orders");
        assert_eq!(cache.entries()[&id].compose_service, "db");
        assert!(!cache.observe_at(&[a.clone(), b.clone()], now));
        assert!(!cache.observe_at(&[a.clone(), b.clone(), c.clone()], now));
        let later = now + Duration::from_secs(60);
        assert!(cache.observe_at(&[b.clone(), c.clone()], later));
        assert!(cache.entries().is_empty(), "discard a departed container");
        assert!(!cache.observe_at(&[b, c], later + Duration::from_secs(300)));
        assert!(!cache.observe_at(&[], later + Duration::from_secs(600)));
    }

    #[test]
    fn docker_cgroups_accept_v1_v2_rootless_and_nested_paths() {
        let id = "a1".repeat(32);
        for path in [
            format!("/docker/{id}"),
            format!("/system.slice/docker-{id}.scope"),
            format!("/user.slice/user-1000.slice/user@1000.service/docker-{id}.scope/helpers"),
        ] {
            for prefix in ["0::", "7:cpu,cpuacct:", "4:memory:"] {
                let text = format!("5:pids:/unrelated\n{prefix}{path}\n");
                assert_eq!(from_cgroup(&text), Some(id.as_str()));
            }
        }
    }

    #[test]
    fn cgroups_reject_other_runtimes_partial_names_and_malformed_ids() {
        let id = "a".repeat(64);
        for text in [
            "".into(),
            format!("0::/kubepods/{id}"),
            format!("0::/not-docker/{id}"),
            format!("0::/system.slice/not-docker-{id}.scope"),
            "0::/docker/not-an-id".into(),
            format!("0::/docker/{}", "a".repeat(63)),
            format!("0::/docker/{}", "g".repeat(64)),
            format!("/docker/{id}"),
        ] {
            assert_eq!(from_cgroup(&text), None, "{text}");
        }
    }

    #[test]
    fn shim_attribution_requires_executable_namespace_and_complete_id_arguments() {
        let id = "b".repeat(64);
        let args: Vec<OsString> = [
            "shim",
            "-namespace",
            "moby",
            "-id",
            &id,
            "-address",
            "/run/containerd/containerd.sock",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let exe = Some(Path::new("/usr/bin/containerd-shim-runc-v2"));
        assert_eq!(from_shim(exe, &args), Some(id.as_str()));
        assert_eq!(from_shim(Some(Path::new("/bin/echo")), &args), None);
        assert_eq!(from_shim(None, &args), None);
        let mut unreadable_exe = args.clone();
        unreadable_exe[0] = "/usr/bin/containerd-shim-runc-v2".into();
        assert_eq!(from_shim(None, &unreadable_exe), Some(id.as_str()));
        assert_eq!(
            from_shim(Some(Path::new("/bin/echo")), &unreadable_exe),
            None
        );
        let mut unrelated = args.clone();
        unrelated[2] = "k8s.io".into();
        assert_eq!(from_shim(exe, &unrelated), None);
        for count in [0, 2, 4] {
            assert_eq!(from_shim(exe, &args[..count]), None);
        }
        let mut invalid = args;
        invalid[4] = "not-a-container".into();
        assert_eq!(from_shim(exe, &invalid), None);
    }
}
