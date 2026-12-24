use gpui::{AppContext as _, Entity, TestAppContext};
use syswatch_core::remote::{Hop, Route};

use crate::hosts::Hosts;
use crate::ssh::Ssh;
use crate::store::Store;

/// A way that leads nowhere, and takes long to.
pub fn route(name: &str) -> Route {
    Route {
        name: name.into(),
        hops: vec![Hop {
            // An address for documentation.
            host: "192.0.2.1".into(),
            port: 22,
            user: "alex".into(),
            keys: Vec::new(),
        }],
    }
}

pub fn unreachable_hosts(names: &[&str], cx: &mut TestAppContext) -> Entity<Hosts> {
    let store = Store::in_memory();
    for name in names {
        store.add(route(name)).unwrap();
    }
    let ssh = Ssh::new(store.clone(), 1000).unwrap();
    cx.new(|cx| Hosts::new(store, ssh, cx))
}

fn pixel() -> crate::Device {
    crate::Device {
        name: "Pixel".into(),
        insets: async_channel::bounded(1).1,
        raw_keys: true,
        leave: |_| {},
        updater: None,
    }
}

#[gpui::test]
fn the_app_opens_over_what_is_kept(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    cx.update(|cx| crate::launch(directory.path(), pixel(), cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert!(directory.path().join("id_ed25519").exists());
}

#[gpui::test]
fn what_cannot_be_read_is_said(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("hosts.json"), "{").unwrap();
    cx.update(|cx| crate::launch(directory.path(), pixel(), cx).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    let kept = std::fs::read_to_string(directory.path().join("hosts.json")).unwrap();
    assert_eq!(kept, "{", "it is left as it is");
}
