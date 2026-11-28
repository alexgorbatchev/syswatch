//! What keys do. One table drives both key handling and the key list.

use gpui::Keystroke;
use syswatch_core::process_tree::Step;

use crate::metrics::PanelId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Quit,
    Zoom(PanelId),
    /// Leave the key list, else the zoomed panel.
    Back,
    Pause,
    Keys,
    Move(Step),
    /// Move by a screenful.
    PageUp,
    PageDown,
    Expand,
    Collapse,
}

/// Keys shown to people: what to press and what it does.
pub const KEYS: &[(&str, &str)] = &[
    ("↑ ↓ / k j", "select a process row"),
    ("PgUp PgDn", "select a screenful away"),
    ("Home End", "select the first or last row"),
    ("Enter / Space", "expand or collapse the row"),
    ("→ ←", "expand, collapse the row"),
    ("1-6", "zoom a panel, again to leave it"),
    ("Esc", "leave the zoomed panel"),
    ("p", "pause or resume sampling"),
    ("?", "show or hide these keys"),
    ("q", "quit"),
];

/// The command a keystroke asks for.
pub fn command(keystroke: &Keystroke) -> Option<Command> {
    let modifiers = &keystroke.modifiers;
    if modifiers.platform || modifiers.control {
        return matches!(keystroke.key.as_str(), "q" | "w" | "c").then_some(Command::Quit);
    }
    if modifiers.alt {
        return None;
    }
    // Layouts reach `?` through different physical keys, so match what was typed.
    if keystroke.key_char.as_deref() == Some("?") {
        return Some(Command::Keys);
    }
    Some(match keystroke.key.as_str() {
        "q" => Command::Quit,
        "escape" => Command::Back,
        "p" => Command::Pause,
        "?" => Command::Keys,
        "/" if modifiers.shift => Command::Keys,
        "up" | "k" => Command::Move(Step::Previous(1)),
        "down" | "j" => Command::Move(Step::Next(1)),
        "pageup" => Command::PageUp,
        "pagedown" => Command::PageDown,
        "home" => Command::Move(Step::First),
        "end" => Command::Move(Step::Last),
        "enter" | "space" => Command::Move(Step::Toggle),
        "right" => Command::Expand,
        "left" => Command::Collapse,
        key => Command::Zoom(PanelId::from_digit(key.parse().ok()?)?),
    })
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
            ("q", Command::Quit),
            ("cmd-q", Command::Quit),
            ("ctrl-c", Command::Quit),
            ("escape", Command::Back),
            ("p", Command::Pause),
            ("shift-/", Command::Keys),
            ("?", Command::Keys),
            ("up", Command::Move(Step::Previous(1))),
            ("j", Command::Move(Step::Next(1))),
            ("pageup", Command::PageUp),
            ("pagedown", Command::PageDown),
            ("home", Command::Move(Step::First)),
            ("end", Command::Move(Step::Last)),
            ("enter", Command::Move(Step::Toggle)),
            ("space", Command::Move(Step::Toggle)),
            ("right", Command::Expand),
            ("left", Command::Collapse),
            ("3", Command::Zoom(PanelId::Net)),
        ];
        for (key, expected) in cases {
            assert_eq!(parsed(key), Some(expected), "{key}");
        }
    }

    #[test]
    fn other_keys_do_nothing() {
        for key in ["x", "7", "0", "alt-q", "ctrl-p", "cmd-1", "/"] {
            assert_eq!(parsed(key), None, "{key}");
        }
    }

    #[test]
    fn a_typed_question_mark_works_on_any_layout() {
        let mut keystroke = Keystroke::parse("shift-ß").unwrap();
        keystroke.key_char = Some("?".into());
        assert_eq!(command(&keystroke), Some(Command::Keys));
    }
}
