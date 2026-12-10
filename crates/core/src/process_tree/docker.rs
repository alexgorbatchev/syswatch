//! Snapshot-only Docker grouping, independent of OS parent relationships.

use std::collections::BTreeMap;

use super::ownership::{executable_name, shell};
use super::{Build, GroupKey, RowKey, Totals, TreeGroup, TreeRow};
use crate::collect::ProcTick;

pub(super) fn infrastructure(p: &ProcTick) -> bool {
    matches!(executable_name(p), "docker" | "dockerd" | "docker-proxy")
}

/// When the daemon cannot name the container, only name a workload its
/// visible programs agree on. A shim, init or shell identifies no workload.
fn workload<'a>(members: &[&'a ProcTick]) -> Option<&'a str> {
    let mut programs = members.iter().map(|p| executable_name(p)).filter(|name| {
        !shell(name)
            && !matches!(
                *name,
                "" | "init" | "tini" | "docker-init" | "dumb-init" | "containerd-shim"
            )
            && !name.starts_with("containerd-shim-")
    });
    let name = programs.next()?;
    programs.all(|other| other == name).then_some(name)
}

pub(super) fn append<'a>(
    rows: &mut Vec<TreeRow<'a>>,
    build: &Build<'a, '_>,
    group: &TreeGroup<'a>,
) {
    let mut containers: BTreeMap<&str, Vec<&ProcTick>> = BTreeMap::new();
    let mut children = Vec::new();
    for &p in &group.members {
        if let Some(id) = p.docker_container.as_deref() {
            containers.entry(id).or_default().push(p);
        } else {
            children.push(build.process_row(p, &group.key, 1));
        }
    }
    for (id, members) in containers {
        let name = build
            .snap
            .containers
            .get(id)
            .map(|container| container.name.as_str())
            .filter(|name| !name.is_empty())
            .or_else(|| workload(&members));
        let short: String = id.chars().take(12).collect();
        let label = match name {
            Some(name) => format!("{name} · {short}"),
            None => short,
        };
        children.push(TreeRow {
            collapsed_from: None,
            key: RowKey::Container(id.into()),
            label,
            icon: '\u{f0868}',
            depth: 1,
            totals: Totals::of(build.snap, members.iter().copied()),
            count: members.len(),
            process: None,
            owner: None,
            members,
            group: GroupKey::Docker,
        });
    }
    let children = build.sorted(children, |row| row);
    for row in children {
        let expanded = build.expansion.contains(&row.key);
        let members = if expanded && row.process.is_none() {
            row.members.clone()
        } else {
            Vec::new()
        };
        rows.push(row);
        for p in members {
            rows.push(build.process_row(p, &GroupKey::Docker, 2));
        }
    }
}
