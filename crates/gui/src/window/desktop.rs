//! The system's file manager.

use std::path::Path;

use gpui::App;

#[cfg(not(test))]
pub(super) fn open(folder: &Path, cx: &App) {
    cx.open_with_system(folder);
}

#[cfg(not(test))]
pub(super) fn reveal(file: &Path, cx: &App) {
    cx.reveal_path(file);
}

/// Test platforms have no file manager.
#[cfg(test)]
pub(super) fn open(_: &Path, _: &App) {}

#[cfg(test)]
pub(super) fn reveal(_: &Path, _: &App) {}
