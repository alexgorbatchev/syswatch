//! Snapshot-only location identities for grouping and ancestry boundaries.
use std::path::Path;

use super::{display_path, GroupKey};
use crate::collect::ProcTick;

#[derive(PartialEq, Eq)]
pub(super) enum Location<'a> {
    Checkout {
        host: &'a str,
        repo: &'a str,
        path: &'a str,
    },
    Directory(&'a str),
}

const DELETED: &str = " (deleted)";

/// The directory a process works in, and whether it is no longer there.
pub(super) fn directory(process: &ProcTick) -> Option<(&str, bool)> {
    let path = process.cwd.as_deref()?;
    let (path, deleted) = match path.strip_suffix(DELETED) {
        Some(path) => (path, true),
        None => (path, false),
    };
    // Service managers start daemons and apps at the filesystem root, so it says
    // nothing about what a process works on: those processes group by
    // application, like ones whose directory is unknown.
    Path::new(path).parent()?;
    Some((path, deleted))
}

pub(super) fn of(process: &ProcTick) -> Option<Location<'_>> {
    if let Some(project) = &process.project {
        return Some(Location::Checkout {
            host: &project.host,
            repo: &project.repo,
            path: &project.checkout,
        });
    }
    directory(process).map(|(path, _)| Location::Directory(path))
}

/// The top folder that holds `path`: the one in the home directory, else in the
/// root. Folders under it share its group.
fn top<'a>(path: &'a str, home: Option<&str>) -> &'a str {
    let inside = |base: &str| {
        let rest = path.strip_prefix(base)?;
        // `/home/me` does not hold `/home/mean`.
        let rest = match base.ends_with('/') {
            true => rest,
            false => rest.strip_prefix('/')?,
        };
        let first = rest.split('/').next().filter(|first| !first.is_empty())?;
        let end = path.len() - rest.len() + first.len();
        Some(&path[..end])
    };
    home.filter(|home| *home == path)
        .map(|_| path)
        .or_else(|| inside(home?))
        .or_else(|| inside("/"))
        .unwrap_or(path)
}

/// The deepest folder that holds both.
pub(super) fn common<'a>(a: &'a str, b: &str) -> &'a str {
    let mut end = 0;
    let mut at = 0;
    for (one, other) in a.split('/').zip(b.split('/')) {
        if one != other {
            break;
        }
        at += one.len();
        end = at;
        at += 1;
    }
    &a[..end]
}

impl Location<'_> {
    pub fn group(&self, home: Option<&str>) -> (GroupKey, String, char) {
        match self {
            Self::Checkout { host, repo, .. } => (
                GroupKey::Project {
                    host: (*host).into(),
                    repo: (*repo).into(),
                },
                (*repo).into(),
                '\u{e725}',
            ),
            Self::Directory(path) => (
                GroupKey::Directory {
                    path: top(path, home).into(),
                },
                display_path(path, home),
                '\u{f07b}',
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_share_the_one_at_the_top() {
        let home = Some("/home/me");
        for (path, expected) in [
            ("/home/me/.t3/worktrees/a", "/home/me/.t3"),
            ("/home/me/.t3", "/home/me/.t3"),
            ("/home/me", "/home/me"),
            ("/home/mean/x", "/home"),
            ("/tmp/a/b", "/tmp"),
            ("/tmp", "/tmp"),
        ] {
            assert_eq!(top(path, home), expected, "{path}");
        }
        assert_eq!(top("/home/me/a", None), "/home");
    }

    #[test]
    fn the_common_folder_ends_at_a_whole_name() {
        assert_eq!(common("/a/b/c", "/a/b/d"), "/a/b");
        assert_eq!(common("/a/bc", "/a/bd"), "/a");
        assert_eq!(common("/a/b", "/a/b"), "/a/b");
        assert_eq!(common("/a/b", "/a/b/c"), "/a/b");
        assert_eq!(common("/a", "/b"), "");
    }
}
