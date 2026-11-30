//! Checkouts nested by what their paths share.
use std::collections::BTreeMap;

/// A place in a repository's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place<'p> {
    Checkout(&'p str),
    /// A folder that several checkouts are in, however deep.
    Folder(&'p str, Vec<Place<'p>>),
}

impl<'p> Place<'p> {
    pub fn path(&self) -> &'p str {
        match self {
            Self::Checkout(path) | Self::Folder(path, _) => path,
        }
    }

    /// Every checkout there.
    pub fn checkouts(&self) -> Vec<&'p str> {
        match self {
            Self::Checkout(path) => vec![path],
            Self::Folder(_, places) => places.iter().flat_map(Self::checkouts).collect(),
        }
    }
}

/// Whether `path` is in the folder `folder`, not that itself.
fn is_in(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
}

/// The deepest folder that all `paths` are in.
fn shared<'p>(paths: &[&'p str]) -> Option<&'p str> {
    let mut folder = *paths.first()?;
    loop {
        folder = &folder[..folder.rfind('/')?];
        if paths.iter().all(|path| is_in(path, folder)) {
            return Some(folder);
        }
    }
}

/// The checkouts at `paths` in the folders that several of them share. The home
/// directory and the root, and what is over them, say nothing about a checkout
/// and are no folders here.
pub(super) fn nest<'p>(
    paths: impl IntoIterator<Item = &'p str>,
    home: Option<&str>,
) -> Vec<Place<'p>> {
    let paths: Vec<_> = paths.into_iter().collect();
    let (at_home, elsewhere): (Vec<_>, Vec<_>) = paths
        .into_iter()
        .partition(|path| home.is_some_and(|home| is_in(path, home)));
    let mut places = within(home.unwrap_or(""), at_home);
    places.extend(within("", elsewhere));
    places
}

/// The checkouts at `paths`, which are all in `folder`.
fn within<'p>(folder: &str, paths: Vec<&'p str>) -> Vec<Place<'p>> {
    let mut named: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in paths {
        let rest = path[folder.len()..].trim_start_matches('/');
        let name = rest.split('/').next().unwrap_or(rest);
        named.entry(name).or_default().push(path);
    }
    let mut places = Vec::new();
    for (name, paths) in named {
        // One may hold the others.
        let own = |path: &&str| path[folder.len()..].trim_start_matches('/') == name;
        let (holder, inner): (Vec<_>, Vec<_>) = paths.iter().partition(|path| own(path));
        // Those beside it, when the folder they share is not it.
        let all = if inner.len() == 1 { &paths } else { &inner };
        match shared(all) {
            Some(place) if inner.len() > 1 && !holder.contains(&place) => {
                places.extend(holder.into_iter().map(Place::Checkout));
                places.push(Place::Folder(place, within(place, inner)));
            }
            _ => places.extend(paths.into_iter().map(Place::Checkout)),
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places as an outline, each with what its path adds.
    fn outline(paths: &[&str]) -> Vec<String> {
        fn add(places: &[Place<'_>], folder: &str, depth: usize, lines: &mut Vec<String>) {
            for place in places {
                let label = place.path()[folder.len()..].trim_start_matches('/');
                lines.push(format!("{}{label}", "  ".repeat(depth)));
                if let Place::Folder(path, inner) = place {
                    add(inner, path, depth + 1, lines);
                }
            }
        }
        let mut lines = Vec::new();
        let places = nest(paths.iter().copied(), Some("/home/me"));
        add(&places, "", 0, &mut lines);
        lines
    }

    #[test]
    fn checkouts_nest_in_the_folders_they_share() {
        assert_eq!(
            outline(&[
                "/home/me/.cache/worker/workspaces/5cd8",
                "/home/me/.worktrees/storefront/one",
                "/home/me/.worktrees/storefront/two",
                "/home/me/.worktrees/storefront/three",
                "/home/me/development/storefront",
            ]),
            [
                "home/me/.cache/worker/workspaces/5cd8",
                "home/me/.worktrees/storefront",
                "  one",
                "  three",
                "  two",
                "home/me/development/storefront",
            ]
        );
    }

    #[test]
    fn folders_nest_in_folders() {
        assert_eq!(
            outline(&[
                "/srv/a/x/1",
                "/srv/a/x/2",
                "/srv/a/y/1",
                "/srv/a/y/2",
                "/opt/z"
            ]),
            ["opt/z", "srv/a", "  x", "    1", "    2", "  y", "    1", "    2",]
        );
    }

    #[test]
    fn home_and_the_root_are_no_folders() {
        assert_eq!(
            outline(&["/home/me/a/x", "/home/me/b/x", "/home/you/x", "/x"]),
            ["home/me/a/x", "home/me/b/x", "home/you/x", "x"]
        );
        assert_eq!(outline(&["/home/me/x"]), ["home/me/x"]);
        assert!(outline(&[]).is_empty());
        // Names that begin alike share nothing.
        assert_eq!(
            outline(&["/home/me/work/a", "/home/me/workshop/a"]),
            ["home/me/work/a", "home/me/workshop/a"]
        );
        assert_eq!(
            outline(&["/home/me/work/ab", "/home/me/work/ac"]),
            ["home/me/work", "  ab", "  ac"]
        );
    }

    #[test]
    fn worktrees_in_a_checkout_are_beside_it() {
        assert_eq!(
            outline(&[
                "/home/me/repos/app",
                "/home/me/repos/app/.workspaces/a",
                "/home/me/repos/app/.workspaces/b",
            ]),
            [
                "home/me/repos",
                "  app",
                "  app/.workspaces",
                "    a",
                "    b",
            ]
        );
        assert_eq!(
            outline(&["/srv/app", "/srv/app/a", "/srv/app/b"]),
            ["srv", "  app", "  app/a", "  app/b"],
            "a checkout is not also a folder"
        );
        assert_eq!(
            outline(&["/srv/app", "/srv/app/w/a"]),
            ["srv", "  app", "  app/w/a"]
        );
    }

    #[test]
    fn every_checkout_is_somewhere_once() {
        let paths = ["/a/b", "/a/b/c", "/a/b/c/d", "/a/e", "/f/g/h", "/f/g/i"];
        let places = nest(paths, None);
        let mut found: Vec<_> = places.iter().flat_map(Place::checkouts).collect();
        found.sort_unstable();
        assert_eq!(found, paths);
    }
}
