//! What people set, and how much of the past charts show.

use gpui::Context;
use syswatch_core::config::{HistorySettings, Settings, SettingsFile};
use syswatch_core::process_tree::display_path;

use crate::TICK_MS;

/// How much of the past charts show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    /// What suits each chart.
    #[default]
    Auto,
    Minutes(u64),
}

impl Range {
    const MINUTES: [u64; 5] = [5, 15, 30, 60, 120];

    /// The ranges there is a past for.
    pub fn offered(history: HistorySettings) -> impl Iterator<Item = Self> {
        let most = history.keep_secs / 60;
        let minutes = Self::MINUTES.into_iter().filter(move |m| *m <= most);
        std::iter::once(Self::Auto).chain(minutes.map(Self::Minutes))
    }

    pub fn title(self) -> String {
        match self {
            Self::Auto => "Auto".into(),
            Self::Minutes(60) => "1 hour".into(),
            Self::Minutes(minutes) if minutes % 60 == 0 => format!("{} hours", minutes / 60),
            Self::Minutes(minutes) => format!("{minutes} min"),
        }
    }

    /// Samples across a chart that shows `recent` of them by itself.
    pub fn samples(self, recent: usize) -> usize {
        match self {
            Self::Auto => recent,
            Self::Minutes(minutes) => (minutes * 60 * 1000 / TICK_MS) as usize,
        }
    }
}

/// Samples in as much of the past as is kept.
pub fn kept_samples(history: HistorySettings) -> usize {
    (history.keep_secs * 1000 / TICK_MS) as usize
}

pub struct Preferences {
    settings: Settings,
    range: Range,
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
            range: Range::default(),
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
        if Range::offered(history).all(|range| range != self.range) {
            self.range = Range::default();
        }
        if let (Some(file), None) = (&self.file, &self.unreadable) {
            let saved = file.save(&self.settings);
            let path = file.path().display();
            self.unsaved = saved
                .err()
                .map(|error| format!("Cannot write {path}: {error}"));
        }
        cx.notify();
    }

    pub fn range(&self) -> Range {
        self.range
    }

    pub fn set_range(&mut self, range: Range, cx: &mut Context<Self>) {
        self.range = range;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_reach_no_further_than_the_past_kept() {
        let offered = |keep_secs| {
            let history = HistorySettings {
                keep_secs,
                ..HistorySettings::default()
            };
            Range::offered(history)
                .map(Range::title)
                .collect::<Vec<_>>()
        };
        assert_eq!(offered(900), ["Auto", "5 min", "15 min"]);
        assert_eq!(
            offered(7200),
            ["Auto", "5 min", "15 min", "30 min", "1 hour", "2 hours"]
        );
        assert_eq!(Range::Auto.samples(60), 60);
        assert_eq!(Range::Minutes(5).samples(60), 300);
        assert_eq!(kept_samples(HistorySettings::default()), 7200);
    }
}
