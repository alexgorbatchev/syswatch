//! Where configuration is kept, and what it holds besides hosts.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::order::{HostSort, Sort};

/// The directory of every configuration file: `syswatch` in
/// `$XDG_CONFIG_HOME`, which is `~/.config` unless set, on every platform.
pub fn directory() -> Option<PathBuf> {
    directory_in(std::env::var_os("XDG_CONFIG_HOME"), dirs::home_dir())
}

fn directory_in(config: Option<std::ffi::OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    let config = config
        .map(PathBuf::from)
        // The specification ignores relative paths.
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home?.join(".config")))?;
    Some(config.join("syswatch"))
}

/// Replace `path` as a whole, readable by its owner alone, or leave it as it was.
pub fn write(path: &Path, text: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(text)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// How much of the past is kept in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySettings {
    /// Seconds between the moments that can be looked back at.
    pub every_secs: u64,
    /// Seconds of the past that are kept.
    pub keep_secs: u64,
}

impl HistorySettings {
    pub const EVERY: [u64; 5] = [1, 2, 5, 10, 30];
    pub const KEEP: [u64; 6] = [0, 900, 1800, 2700, 3600, 7200];

    pub fn every(self) -> Duration {
        Duration::from_secs(self.every_secs)
    }

    pub fn keep(self) -> Duration {
        Duration::from_secs(self.keep_secs)
    }

    /// What was asked for, within what is offered: a file may hold anything.
    fn within_limits(self) -> Self {
        let nearest = |offered: &[u64], wanted: u64| {
            let distance = |value: &u64| value.abs_diff(wanted);
            offered.iter().copied().min_by_key(distance)
        };
        Self {
            every_secs: nearest(&Self::EVERY, self.every_secs).unwrap_or(5),
            keep_secs: nearest(&Self::KEEP, self.keep_secs).unwrap_or(3600),
        }
    }
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            every_secs: 5,
            keep_secs: 60 * 60,
        }
    }
}

/// Which appearance to use for the desktop app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    #[serde(other)]
    System,
}

/// How the large charts of the desktop app draw what was measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartStyle {
    /// Bars of 3 px, one for each few seconds.
    Bars3,
    /// Bars of 5 px, each for longer.
    Bars5,
    /// Smooth lines over a faint area.
    #[default]
    #[serde(other)]
    Lines,
}

impl ChartStyle {
    /// The width of a bar, in pixels, where the charts are bars.
    pub fn bar(self) -> Option<u32> {
        match self {
            Self::Lines => None,
            Self::Bars3 => Some(3),
            Self::Bars5 => Some(5),
        }
    }
}

/// What people set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePreference,
    /// How the large charts are drawn.
    pub charts: ChartStyle,
    pub history: HistorySettings,
    /// How wide the details are beside a list, where that was changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details_width: Option<u32>,
    /// What the rows of one machine are in the order of, and those of all.
    pub sort: Sort,
    pub all_hosts_sort: HostSort,
}

/// The file that keeps settings.
#[derive(Debug, Clone)]
pub struct SettingsFile(PathBuf);

impl SettingsFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// This user's.
    pub fn of_user() -> Option<Self> {
        Some(Self(directory()?.join("settings.json")))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The settings; the defaults where the file does not exist.
    pub fn load(&self) -> io::Result<Settings> {
        let text = match std::fs::read(&self.0) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(error) => return Err(error),
        };
        let settings: Settings = serde_json::from_slice(&text)?;
        Ok(Settings {
            history: settings.history.within_limits(),
            ..settings
        })
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        let mut text = serde_json::to_vec_pretty(settings)?;
        text.push(b'\n');
        write(&self.0, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_is_where_xdg_puts_it() {
        let home = || Some(PathBuf::from("/home/me"));
        let at = |config: Option<&str>, home| directory_in(config.map(Into::into), home);
        let path = |text| Some(PathBuf::from(text));
        assert_eq!(at(None, home()), path("/home/me/.config/syswatch"));
        assert_eq!(at(Some("/etc/me"), home()), path("/etc/me/syswatch"));
        assert_eq!(at(Some("/etc/me"), None), path("/etc/me/syswatch"));
        for ignored in ["", "relative"] {
            assert_eq!(at(Some(ignored), home()), path("/home/me/.config/syswatch"));
        }
        assert_eq!(at(None, None), None);
        assert!(directory().is_none_or(|path| path.ends_with("syswatch")));
    }

    #[test]
    fn settings_are_kept_between_runs() {
        let directory = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(directory.path().join("new/settings.json"));
        assert_eq!(file.load().unwrap(), Settings::default());
        let settings = Settings {
            theme: ThemePreference::Dark,
            charts: ChartStyle::Bars5,
            history: HistorySettings {
                every_secs: 10,
                keep_secs: 900,
            },
            details_width: Some(480),
            sort: Sort::Memory,
            all_hosts_sort: HostSort {
                by: Sort::Cpu,
                host: Some("web".into()),
            },
        };
        file.save(&settings).unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(text.contains(r#""theme": "dark""#));
        assert!(text.contains(r#""charts": "bars5""#), "{text}");
        assert_eq!(file.load().unwrap(), settings);
        file.save(&Settings::default()).unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(!text.contains("details_width"), "what is not set: {text}");
        assert_eq!(file.load().unwrap(), Settings::default());
        assert!(SettingsFile::of_user()
            .is_none_or(|file| file.path().ends_with("syswatch/settings.json")));
        std::fs::write(file.path(), r#"{"theme":"future","details_width":480}"#).unwrap();
        let settings = file.load().unwrap();
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(settings.details_width, Some(480));
    }

    #[test]
    fn charts_are_lines_unless_bars_were_chosen() {
        assert_eq!(Settings::default().charts, ChartStyle::Lines);
        assert_eq!(ChartStyle::Lines.bar(), None);
        assert_eq!(ChartStyle::Bars3.bar(), Some(3));
        assert_eq!(ChartStyle::Bars5.bar(), Some(5));
        let read = |text: &str| serde_json::from_str::<Settings>(text).unwrap().charts;
        assert_eq!(read(r#"{"charts":"bars3"}"#), ChartStyle::Bars3);
        assert_eq!(read(r#"{"charts":"bars5"}"#), ChartStyle::Bars5);
        assert_eq!(read(r#"{"charts":"sparkles"}"#), ChartStyle::Lines);
        assert_eq!(read("{}"), ChartStyle::Lines);
    }

    #[test]
    fn a_file_cannot_ask_for_more_than_is_offered() {
        let directory = tempfile::tempdir().unwrap();
        let file = SettingsFile::new(directory.path().join("settings.json"));
        std::fs::write(
            file.path(),
            r#"{"history":{"every_secs":0,"keep_secs":999999999},"other":1}"#,
        )
        .unwrap();
        let settings = file.load().unwrap();
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(
            (settings.history.every_secs, settings.history.keep_secs),
            (1, 7200)
        );
        std::fs::write(file.path(), "{").unwrap();
        assert!(file.load().is_err());
        assert!(SettingsFile::new(directory.path()).load().is_err());
    }
}
