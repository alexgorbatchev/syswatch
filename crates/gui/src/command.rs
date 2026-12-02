//! What the app can be asked to do. One table drives both key handling and the
//! shortcut list; menus and the toolbar send the same commands.

use ely_core::primitives::IconName;
use gpui::{actions, Action, App, KeyBinding, Keystroke, Menu, MenuItem};
use syswatch_core::process_tree::Step;

actions!(
    syswatch,
    [
        Quit,
        CloseWindow,
        TogglePause,
        ShowShortcuts,
        Minimize,
        AddHost,
        ManageHosts,
        ShowSettings
    ]
);

/// Show a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = syswatch, no_json)]
pub struct Show(pub View);

/// Do something while rows are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = syswatch, no_json)]
pub struct Finding(pub Command);

/// Navigate with a shortcut scoped to the process list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = syswatch, no_json)]
pub struct Navigate(pub Command);

pub const PROCESS_LIST_KEYS: &str = "ProcessList";

/// What fills the window under the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum View {
    /// Every subsystem and the processes.
    #[default]
    Overview,
    Cpu,
    Memory,
    Network,
    Disk,
    Processes,
    /// Every machine at once.
    AllHosts,
}

impl View {
    /// The views of one machine.
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Cpu,
        Self::Memory,
        Self::Network,
        Self::Disk,
        Self::Processes,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Processes => "Processes",
            Self::AllHosts => "All Hosts",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::LayoutDashboard,
            Self::Cpu => IconName::Cpu,
            Self::Memory => IconName::MemoryStick,
            Self::Network => IconName::Network,
            Self::Disk => IconName::HardDrive,
            Self::Processes => IconName::List,
            Self::AllHosts => IconName::Server,
        }
    }

    /// The number key that shows it.
    pub fn digit(self) -> usize {
        match self {
            Self::AllHosts => 0,
            view => view as usize + 1,
        }
    }

    fn every() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().chain([Self::AllHosts])
    }

    pub fn from_digit(digit: usize) -> Option<Self> {
        Self::every().find(|view| view.digit() == digit)
    }

    pub fn from_title(title: &str) -> Option<Self> {
        Self::every().find(|view| view.title() == title)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(View),
    /// Leave the shortcut list, else the past, else go back to the overview.
    Back,
    /// Show an earlier moment.
    Earlier,
    Later,
    Pause,
    Shortcuts,
    Move(Step),
    /// Move with every row on the way chosen.
    Extend(Step),
    /// Move by a full or half screenful.
    Page(Page),
    Expand,
    Collapse,
    ExpandBranch(bool),
    /// Open the selected row's menu.
    Menu,
    /// Look for rows.
    Find,
    /// Show the row that was found where it is.
    Reveal,
    /// Show every row again.
    Unfind,
    /// Add a machine reached over SSH.
    AddHost,
    ManageHosts,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Up,
    Down,
    HalfUp,
    HalfDown,
}

impl Page {
    pub fn step(self, visible: usize) -> Step {
        let half = (visible / 2).max(1);
        match self {
            Self::Up => Step::Previous(visible),
            Self::Down => Step::Next(visible),
            Self::HalfUp => Step::Previous(half),
            Self::HalfDown => Step::Next(half),
        }
    }
}

type Shortcut = (&'static [&'static str], &'static str);

/// Shortcuts grouped by host and timeline, process list, and application.
pub const SHORTCUTS: &[&[Shortcut]] = &[
    &[
        (&["1", "2", "3", "4", "5", "6"], "Show host view"),
        (&["0"], "Show all hosts"),
        (
            &["escape"],
            "Back to now, hide process details, or go to Overview",
        ),
        (&["[", "]"], "Look at an earlier or later moment"),
        (&["p"], "Pause or resume"),
    ],
    &[
        (&["up", "down", "k", "j"], "Select a process"),
        (&["shift-up"], "Select several"),
        (&["pageup", "pagedown"], "Select a screenful away"),
        (&["ctrl-u", "ctrl-d"], "Select half a screen away"),
        (&["home", "g g"], "Select the first row"),
        (&["end", "shift-g"], "Select the last row"),
        (&["enter"], "Expand or collapse"),
        (&["right", "l"], "Expand"),
        (&["left", "h"], "Collapse"),
        (&[EXPAND_ALL_KEYS], "Expand all"),
        (&[COLLAPSE_ALL_KEYS], "Collapse all"),
        (&["shift-f10"], "Open the row's menu"),
        (&["/", "secondary-f"], "Find processes"),
    ],
    &[
        (&["secondary-n"], "Add a host"),
        (&["secondary-,"], "Settings"),
        (&["?"], "Show these shortcuts"),
        (&["secondary-w"], "Close the window"),
        (&["secondary-q"], "Quit"),
    ],
];

/// The command a plain keystroke asks for. Shortcuts with a modifier are
/// [`bind`]ings.
pub fn command(keystroke: &Keystroke) -> Option<Command> {
    let modifiers = &keystroke.modifiers;
    if modifiers.platform || modifiers.control || modifiers.alt {
        return None;
    }
    // Layouts reach `?` and `/` through different physical keys, so match what was typed.
    match keystroke.key_char.as_deref() {
        Some("?") => return Some(Command::Shortcuts),
        Some("/") if keystroke.key != "/" => return Some(Command::Find),
        _ => {}
    }
    Some(match keystroke.key.as_str() {
        "escape" => Command::Back,
        "p" => Command::Pause,
        "[" => Command::Earlier,
        "]" => Command::Later,
        "?" => Command::Shortcuts,
        "/" if modifiers.shift => Command::Shortcuts,
        "/" => Command::Find,
        "up" if modifiers.shift => Command::Extend(Step::Previous(1)),
        "down" if modifiers.shift => Command::Extend(Step::Next(1)),
        "home" if modifiers.shift => Command::Extend(Step::First),
        "end" if modifiers.shift => Command::Extend(Step::Last),
        "up" | "k" => Command::Move(Step::Previous(1)),
        "down" | "j" => Command::Move(Step::Next(1)),
        "pageup" => Command::Page(Page::Up),
        "pagedown" => Command::Page(Page::Down),
        "home" => Command::Move(Step::First),
        "end" => Command::Move(Step::Last),
        "enter" | "space" => Command::Move(Step::Toggle),
        "right" => Command::Expand,
        "left" => Command::Collapse,
        "menu" => Command::Menu,
        "f10" if modifiers.shift => Command::Menu,
        key => Command::Show(View::from_digit(key.parse().ok()?)?),
    })
}

/// A key with the platform's command key.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// The keys that add a host.
pub const ADD_HOST_KEYS: &str = secondary!("n");
/// The keys that look for rows.
pub const FIND_KEYS: &str = secondary!("f");
/// The keys that show the settings.
pub const SETTINGS_KEYS: &str = secondary!(",");
pub const EXPAND_ALL_KEYS: &str = "alt-right";
pub const COLLAPSE_ALL_KEYS: &str = "alt-left";

/// Bind what keys do while rows are looked for.
pub fn bind_finding(cx: &mut App) {
    // The field's own keys yield to these, which are bound later.
    let finding =
        |keys, command| KeyBinding::new(keys, Finding(command), Some("Finder > ElyInput"));
    let next = Command::Move(Step::Next(1));
    let previous = Command::Move(Step::Previous(1));
    cx.bind_keys([
        KeyBinding::new(FIND_KEYS, Finding(Command::Find), None),
        finding("down", next),
        finding("ctrl-n", next),
        finding("ctrl-j", next),
        finding("up", previous),
        finding("ctrl-p", previous),
        finding("ctrl-k", previous),
        finding("shift-down", Command::Extend(Step::Next(1))),
        finding("shift-up", Command::Extend(Step::Previous(1))),
        finding("pagedown", Command::Page(Page::Down)),
        finding("pageup", Command::Page(Page::Up)),
        finding("enter", Command::Reveal),
        finding("escape", Command::Unfind),
        finding("shift-f10", Command::Menu),
        finding("menu", Command::Menu),
    ]);
}

/// Bind list shortcuts, including the two-keystroke jump to the top.
pub fn bind_navigation(cx: &mut App) {
    cx.bind_keys(
        [
            ("h", Command::Collapse),
            ("l", Command::Expand),
            (EXPAND_ALL_KEYS, Command::ExpandBranch(true)),
            (COLLAPSE_ALL_KEYS, Command::ExpandBranch(false)),
            ("g g", Command::Move(Step::First)),
            ("shift-g", Command::Move(Step::Last)),
            ("ctrl-u", Command::Page(Page::HalfUp)),
            ("ctrl-d", Command::Page(Page::HalfDown)),
        ]
        .map(|(keys, command)| KeyBinding::new(keys, Navigate(command), Some(PROCESS_LIST_KEYS))),
    );
}

/// Bind the shortcuts menus show.
pub fn bind(cx: &mut App) {
    let show = |keys, view| KeyBinding::new(keys, Show(view), None);
    cx.bind_keys([
        KeyBinding::new(secondary!("q"), Quit, None),
        KeyBinding::new(secondary!("w"), CloseWindow, None),
        KeyBinding::new(secondary!("m"), Minimize, None),
        KeyBinding::new(ADD_HOST_KEYS, AddHost, None),
        KeyBinding::new(SETTINGS_KEYS, ShowSettings, None),
        show(secondary!("0"), View::AllHosts),
        show(secondary!("1"), View::Overview),
        show(secondary!("2"), View::Cpu),
        show(secondary!("3"), View::Memory),
        show(secondary!("4"), View::Network),
        show(secondary!("5"), View::Disk),
        show(secondary!("6"), View::Processes),
    ]);
}

/// The menu bar. macOS names the first menu after the application.
pub fn menus() -> Vec<Menu> {
    vec![
        Menu::new("SysWatch").items([
            MenuItem::action("Settings…", ShowSettings),
            MenuItem::separator(),
            MenuItem::action("Quit SysWatch", Quit),
        ]),
        Menu::new("View").items(
            View::every()
                .map(|view| MenuItem::action(view.title(), Show(view)))
                .chain([
                    MenuItem::separator(),
                    MenuItem::action("Find Processes", Finding(Command::Find)),
                    MenuItem::action("Pause or Resume", TogglePause),
                ]),
        ),
        Menu::new("Hosts").items([
            MenuItem::action("Add Host…", AddHost),
            MenuItem::action("Manage Hosts…", ManageHosts),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Help").items([MenuItem::action("Keyboard Shortcuts", ShowShortcuts)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(key: &'static str) -> Option<Command> {
        command(&Keystroke::parse(key).unwrap())
    }

    #[test]
    fn keys_map_to_commands() {
        let cases = [
            ("escape", Command::Back),
            ("p", Command::Pause),
            ("[", Command::Earlier),
            ("]", Command::Later),
            ("shift-/", Command::Shortcuts),
            ("/", Command::Find),
            ("?", Command::Shortcuts),
            ("up", Command::Move(Step::Previous(1))),
            ("j", Command::Move(Step::Next(1))),
            ("pageup", Command::Page(Page::Up)),
            ("pagedown", Command::Page(Page::Down)),
            ("shift-up", Command::Extend(Step::Previous(1))),
            ("shift-down", Command::Extend(Step::Next(1))),
            ("shift-home", Command::Extend(Step::First)),
            ("shift-end", Command::Extend(Step::Last)),
            ("home", Command::Move(Step::First)),
            ("end", Command::Move(Step::Last)),
            ("enter", Command::Move(Step::Toggle)),
            ("space", Command::Move(Step::Toggle)),
            ("right", Command::Expand),
            ("left", Command::Collapse),
            ("shift-f10", Command::Menu),
            ("menu", Command::Menu),
            ("1", Command::Show(View::Overview)),
            ("6", Command::Show(View::Processes)),
            ("0", Command::Show(View::AllHosts)),
        ];
        for (key, expected) in cases {
            assert_eq!(parsed(key), Some(expected), "{key}");
        }
    }

    #[test]
    fn other_keys_do_nothing() {
        for key in ["x", "q", "7", "8", "alt-p", "ctrl-p", "cmd-1", "f10"] {
            assert_eq!(parsed(key), None, "{key}");
        }
    }

    #[test]
    fn a_typed_question_mark_works_on_any_layout() {
        let mut keystroke = Keystroke::parse("shift-ß").unwrap();
        keystroke.key_char = Some("?".into());
        assert_eq!(command(&keystroke), Some(Command::Shortcuts));
        // As on a German one.
        let mut keystroke = Keystroke::parse("shift-7").unwrap();
        keystroke.key_char = Some("/".into());
        assert_eq!(command(&keystroke), Some(Command::Find));
    }

    #[test]
    fn views_are_found_by_their_title() {
        for view in View::every() {
            assert_eq!(View::from_title(view.title()), Some(view));
            assert_eq!(View::from_digit(view.digit()), Some(view));
        }
        assert_eq!(View::from_title("Settings"), None);
    }
}
