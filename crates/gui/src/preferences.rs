//! What people set, and how much of the past charts show.

use gpui::Context;
use syswatch_core::config::{HistorySettings, Settings, SettingsFile};
use syswatch_core::process_tree::display_path;

pub struct Preferences {
    settings: Settings,
    file: Option<SettingsFile>,
    /// Why the file could not be read. It is not written over.
    unreadable: Option<String>,
    /// Why the last change could not be saved.
    unsaved: Option<String>,
}

impl Preferences {
    /// This user's.
    pub fn of_user() -> Self {
        Self::new(SettingsFile::of_user())
    }

    pub fn new(file: Option<SettingsFile>) -> Self {
        let loaded = file.as_ref().map(SettingsFile::load);
        let (settings, error) = match loaded {
            None => (Settings::default(), None),
            Some(Ok(settings)) => (settings, None),
            Some(Err(error)) => (Settings::default(), Some(error)),
        };
        Self {
            unreadable: error
                .zip(file.as_ref())
                .map(|(error, file)| format!("Cannot read {}: {error}", file.path().display())),
            settings,
            unsaved: None,
            file,
        }
    }

    pub fn history(&self) -> HistorySettings {
        self.settings.history
    }

    /// What is wrong with the file.
    pub fn broken(&self) -> Option<&str> {
        self.unreadable.as_deref().or(self.unsaved.as_deref())
    }

    /// Where settings are kept, as people write it.
    pub fn path(&self) -> Option<String> {
        let path = self.file.as_ref()?.path().to_string_lossy();
        let home = dirs::home_dir();
        let home = home.as_ref().map(|home| home.to_string_lossy());
        Some(display_path(&path, home.as_deref()))
    }

    /// Use `history` from now on, also where it cannot be saved.
    pub fn set_history(&mut self, history: HistorySettings, cx: &mut Context<Self>) {
        self.settings.history = history;
        if let (Some(file), None) = (&self.file, &self.unreadable) {
            let saved = file.save(&self.settings);
            let path = file.path().display();
            self.unsaved = saved
                .err()
                .map(|error| format!("Cannot write {path}: {error}"));
        }
        cx.notify();
    }
}
