//! The syswatch phone app: other machines, and nothing of the phone itself.
//!
//! - [`store`] keeps hosts and the phone's own key,
//! - [`ssh`] is the way to them, in this process, and [`hosts`] the connections,
//! - [`app`] is the way between screens: [`list`] shows a host's processes, [`pair`]
//!   takes hosts from a computer and [`form`] has one typed,
//! - [`update`] shows its version and has a newer one put in its place,
//! - [`parts`] is what screens are made of, in sizes for fingers.
//!
//! What screens show comes from the core's models, and how it looks from the desktop
//! app's pieces. Only `android` knows what it runs on.

use std::path::Path;

use anyhow::Context as _;
use async_channel::Receiver;
use gpui::{App, AppContext as _, Edges, WindowOptions};

#[cfg(target_os = "android")]
mod android;
pub mod app;
pub mod form;
pub mod hosts;
pub mod list;
pub mod pair;
pub mod parts;
pub mod ssh;
pub mod store;
pub mod update;

use app::{Broken, Phones};
use hosts::Hosts;
use ssh::Ssh;
use store::Store;
use syswatch_pairing::Finder;

/// How often hosts are measured: less often than at a desk, for the battery.
pub const TICK_MS: u64 = 2000;

/// Make fonts and the theme available to screens.
pub fn init(cx: &mut App) -> anyhow::Result<()> {
    syswatch_gui::init_with(init_ely, cx)
}

#[cfg(not(test))]
fn init_ely(cx: &mut App) -> anyhow::Result<()> {
    ely_core::init(cx)
}

/// Test platforms have no assets to load Ely's fonts from.
#[cfg(test)]
fn init_ely(cx: &mut App) -> anyhow::Result<()> {
    ely_core::init_for_tests(cx);
    Ok(())
}

/// The phone.
pub struct Device {
    pub name: String,
    /// How many of the screen's dots something else lies over at each edge.
    pub insets: Receiver<Edges<f32>>,
    /// Whether the platform leaves it to the app to type what keys say.
    pub raw_keys: bool,
    /// Goes back to what was shown before the app.
    pub leave: fn(&mut App),
    /// Puts newer versions of the app in its place, where the platform can.
    pub updater: Option<update::Updater>,
}

/// Open the app over what `directory` keeps.
pub fn launch(directory: &Path, device: Device, cx: &mut App) -> anyhow::Result<()> {
    init(cx)?;
    let store = Store::open(directory).and_then(|store| {
        let ssh = Ssh::new(store.clone(), TICK_MS)?;
        Ok((store, ssh))
    });
    let options = WindowOptions::default();
    let opened = match store {
        Ok((store, ssh)) => cx
            .open_window(options, |window, cx| {
                let hosts = cx.new(|cx| Hosts::new(store, ssh, cx));
                cx.new(|cx| {
                    let mut phones = Phones::new(hosts, device.name, Finder::new, window, cx);
                    phones.keep_clear_of(device.insets, cx);
                    phones.leave_with(device.leave);
                    if let Some(updater) = device.updater {
                        phones.update_with(updater, cx);
                    }
                    if device.raw_keys {
                        phones.type_raw_keys();
                    }
                    phones
                })
            })
            .map(|_| ()),
        Err(error) => cx
            .open_window(options, |_, cx| {
                cx.new(|_| Broken(format!("What SysWatch keeps cannot be read: {error}")))
            })
            .map(|_| ()),
    };
    opened.context("open the window")?;
    cx.activate(true);
    Ok(())
}

#[cfg(test)]
mod tests;
