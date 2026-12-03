//! What people set, and how much of the past charts show.

use std::time::Duration;

use gpui::{px, Context, Pixels, Task};
use syswatch_core::config::{ChartStyle, HistorySettings, Settings, SettingsFile, ThemePreference};
use syswatch_core::order::{HostSort, Sort};
use syswatch_core::process_tree::display_path;

use crate::components::set_style;
use crate::layout::SIDEBAR;
use crate::theme;

/// What is dragged is saved once it rests for so long.
const REST: Duration = Duration::from_millis(500);

pub struct Preferences {
    settings: Settings,
    details_hidden: bool,
    file: Option<SettingsFile>,
    /// Why the file could not be read. It is not written over.
    unreadable: Option<String>,
    /// Why the last change could not be saved.
    unsaved: Option<String>,
    /// Saves what was changed last.
    saving: Option<Task<()>>,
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
            details_hidden: false,
            unsaved: None,
            saving: None,
            file,
        }
    }

    pub fn history(&self) -> HistorySettings {
        self.settings.history
    }

    pub fn theme(&self) -> ThemePreference {
        self.settings.theme
    }

    pub fn set_theme(&mut self, theme: ThemePreference, cx: &mut Context<Self>) {
        self.settings.theme = theme;
        self.save();
        theme::set_preference(theme, cx);
        cx.notify();
    }

    /// How the large charts are drawn.
    pub fn charts(&self) -> ChartStyle {
        self.settings.charts
    }

    pub fn set_charts(&mut self, charts: ChartStyle, cx: &mut Context<Self>) {
        self.settings.charts = charts;
        self.save();
        set_style(charts, cx);
        // Charts are views of their own, which draw again only when told to.
        cx.refresh_windows();
        cx.notify();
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
        self.save();
        cx.notify();
    }

    pub fn details_visible(&self) -> bool {
        !self.details_hidden
    }

    pub fn set_details_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.details_hidden = !visible;
        cx.notify();
    }

    /// How wide the details are beside a list, where there is room for that.
    pub fn details_width(&self) -> Pixels {
        let width = self.settings.details_width;
        width.map_or(SIDEBAR, |width| px(width as f32))
    }

    /// Have the details this wide from now on. Saved when that is done changing.
    pub fn set_details_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let width = Some(f32::from(width).round() as u32);
        if self.settings.details_width == width {
            return;
        }
        self.settings.details_width = width;
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            // It is gone only with the app, which saves by itself.
            let _ = this.update(cx, |this, cx| {
                this.settle();
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// What the rows of one machine are in the order of.
    pub fn sort(&self) -> Sort {
        self.settings.sort
    }

    pub fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.settings.sort = sort;
        self.save();
        cx.notify();
    }

    /// What the rows of all machines are in the order of.
    pub fn all_hosts_sort(&self) -> &HostSort {
        &self.settings.all_hosts_sort
    }

    pub fn set_all_hosts_sort(&mut self, sort: HostSort, cx: &mut Context<Self>) {
        self.settings.all_hosts_sort = sort;
        self.save();
        cx.notify();
    }

    /// Save what is still to be saved.
    pub fn settle(&mut self) {
        if self.saving.take().is_some() {
            self.save();
        }
    }

    fn save(&mut self) {
        if let (Some(file), None) = (&self.file, &self.unreadable) {
            let saved = file.save(&self.settings);
            let path = file.path().display();
            self.unsaved = saved
                .err()
                .map(|error| format!("Cannot write {path}: {error}"));
        }
    }
}
