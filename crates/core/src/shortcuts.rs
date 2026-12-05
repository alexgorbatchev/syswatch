//! Keyboard shortcuts shown by both desktop frontends.

pub const EXPAND_ALL_KEYS: &str = "alt-right";
pub const COLLAPSE_ALL_KEYS: &str = "alt-left";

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
