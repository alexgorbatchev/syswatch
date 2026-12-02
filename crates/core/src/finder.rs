//! Finding rows by some of their letters, as fzf does.
//!
//! Words are found by letters in their order, whatever is between them. All words have
//! to match, in any order, each in one row or in one that it is in. `'word` matches as
//! it is written, `^word` at the start, `word$` at the end and `!word` where it is not.
//! Capital letters match only themselves.

use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Reverse;

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::procs::Span;
use crate::tone::Tone;

/// Between the rows that a row is in.
const WITHIN: &str = " \u{203a} ";
/// Between a row and its command.
const APART: &str = "  ";
/// Stands for what is left out.
const REST: &str = "\u{2026}";
/// The most characters of a command that are told.
const EXCERPT: usize = 48;

/// What is looked for.
pub struct Query {
    /// Each word, which has to match in a row or in one that it is in.
    words: Vec<Pattern>,
    /// The same words as they are written. Commands are so long that letters alone
    /// are in most of them.
    written: Pattern,
    /// What is in none of them.
    without: Vec<Pattern>,
    /// Room to match in.
    matcher: RefCell<Matcher>,
}

/// What can be found of a row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Text {
    /// The rows it is in, the outermost first.
    pub within: Vec<String>,
    pub label: Vec<Span>,
    pub pid: Option<u32>,
    pub command: Option<String>,
}

/// A row that was found.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hit {
    /// The row's place among all.
    pub at: usize,
    /// What tells which row it is.
    pub label: Vec<Span>,
    /// The places of the characters that matched, in all of the label.
    pub marks: Vec<usize>,
}

/// How well a row was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum By {
    Command,
    /// With the rows it is in.
    Place,
    /// By itself.
    Name,
}

impl Query {
    /// Nothing is looked for without words.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let parse = |text: &str| Pattern::parse(text, CaseMatching::Smart, Normalization::Smart);
        let words = text.split_whitespace();
        let (without, with): (Vec<&str>, Vec<&str>) = words.partition(|word| is_not(word));
        let written = with.iter().map(|word| {
            let special = word.starts_with(['\'', '^']) || word.ends_with('$');
            match special {
                true => (*word).to_owned(),
                false => format!("'{word}"),
            }
        });
        let written: Vec<_> = written.collect();
        Some(Self {
            words: with.into_iter().map(parse).collect(),
            written: parse(&written.join(" ")),
            without: without
                .into_iter()
                .filter_map(|word| Some(parse(word.strip_prefix('!')?)))
                .map(as_written)
                .collect(),
            matcher: RefCell::new(Matcher::new(Config::DEFAULT.match_paths())),
        })
    }

    /// The rows it finds, the best first.
    pub(crate) fn find(&self, rows: impl IntoIterator<Item = (usize, Text)>) -> Vec<Hit> {
        let mut found: Vec<(By, u32, Hit)> = rows
            .into_iter()
            .filter_map(|(at, text)| {
                let (by, score, label, marks) = self.matched(&text)?;
                Some((by, score, Hit { at, label, marks }))
            })
            .collect();
        // Rows that match as well stay in their order.
        found.sort_by_key(|(by, score, hit)| (Reverse((*by, *score)), hit.at));
        found.into_iter().map(|(_, _, hit)| hit).collect()
    }

    fn matched(&self, text: &Text) -> Option<(By, u32, Vec<Span>, Vec<usize>)> {
        let name: String = text.label.iter().map(Span::as_str).collect();
        let parts: Vec<&str> = text
            .within
            .iter()
            .map(String::as_str)
            .chain([name.as_str()])
            .collect();
        let without = |part: &&str| {
            let mut words = self.without.iter();
            words.all(|word| self.score(word, part).is_none())
        };
        if !parts.iter().all(without) {
            return None;
        }
        let within = &parts[..parts.len() - 1];
        if let Some((by, score, marks)) = self.in_parts(&parts) {
            let mut begins = Vec::new();
            let mut length = 0;
            for part in within {
                begins.push(length);
                length += part.chars().count() + WITHIN.chars().count();
            }
            begins.push(length);
            let marks = marks.iter().map(|(of, mark)| begins[*of] + mark);
            return Some((by, score, joined(within, &text.label), marks.collect()));
        }
        let beside = |label: &mut Vec<Span>, text: String, marks: Vec<usize>| {
            let before: usize = label.iter().map(|span| span.text.chars().count()).sum();
            label.push(quiet(format!("{APART}{text}")));
            let marks = marks.into_iter().map(|at| at + before + APART.len());
            marks.collect::<Vec<_>>()
        };
        let pid = text.pid.map(|pid| pid.to_string());
        if let Some((pid, (score, marks))) =
            pid.and_then(|pid| self.score(&self.written, &pid).map(|found| (pid, found)))
        {
            let mut label = joined(within, &text.label);
            let marks = beside(&mut label, pid, marks);
            return Some((By::Name, score, label, marks));
        }
        let command = text.command.as_deref().filter(|text| !text.is_empty())?;
        let (score, marks) = self.score(&self.written, command)?;
        let mut label = joined(within, &text.label);
        let (command, marks) = excerpt(command, &marks);
        let marks = beside(&mut label, command, marks);
        Some((By::Command, score, label, marks))
    }

    /// Where every word matches best in the rows a row is in and in itself, the last
    /// of them: the number of each and the place in it.
    fn in_parts(&self, parts: &[&str]) -> Option<(By, u32, Vec<Mark>)> {
        let last = parts.len() - 1;
        let (mut by, mut total, mut marks) = (By::Name, 0, Vec::new());
        for word in &self.words {
            let found = parts.iter().enumerate().filter_map(|(at, part)| {
                let (score, marks) = self.score(word, part)?;
                Some((at == last, score, at, marks))
            });
            // Of two that match as well, the outer one tells more.
            let (named, score, at, found) =
                found.max_by_key(|(named, score, at, _)| (*named, *score, Reverse(*at)))?;
            if !named {
                by = By::Place;
            }
            total += score;
            marks.extend(found.into_iter().map(|mark| (at, mark)));
        }
        marks.sort_unstable();
        marks.dedup();
        Some((by, total, marks))
    }

    fn score(&self, pattern: &Pattern, text: &str) -> Option<(u32, Vec<usize>)> {
        let (mut characters, mut marks) = (Vec::new(), Vec::new());
        // What other alphabets' texts end with is not found, but for spaces after it.
        let padded;
        let text = match text.is_ascii() {
            true => text,
            false => {
                padded = format!("{text} ");
                &padded
            }
        };
        let text = Utf32Str::new(text, &mut characters);
        let mut matcher = self.matcher.borrow_mut();
        let score = pattern.indices(text, &mut matcher, &mut marks)?;
        marks.sort_unstable();
        marks.dedup();
        Some((score, marks.into_iter().map(|at| at as usize).collect()))
    }
}

/// The number of a row that another is in, or of that itself, and a place in it.
type Mark = (usize, usize);

/// A label after the rows it is in.
fn joined(within: &[&str], label: &[Span]) -> Vec<Span> {
    let before: String = within.iter().flat_map(|part| [*part, WITHIN]).collect();
    let mut joined = Vec::with_capacity(label.len() + 2);
    if !before.is_empty() {
        joined.push(quiet(before));
    }
    joined.extend(label.iter().cloned());
    joined
}

/// What is told of a row that was found where there is room for so many characters, with
/// the places of what matched. Rows it is in that nothing matched in are left out as far
/// as it has to be, the outermost first: cutting would hide what did.
pub fn fitted(label: &[Span], marks: &[usize], room: usize) -> (Vec<Span>, Vec<usize>) {
    let whole = || (label.to_vec(), marks.to_vec());
    let length: usize = label.iter().map(|span| span.text.chars().count()).sum();
    let Some((first, own)) = label.split_first().filter(|_| length > room) else {
        return whole();
    };
    let Some(within) = first.text.strip_suffix(WITHIN) else {
        return whole();
    };
    let own_length = length - first.text.chars().count();
    let apart = WITHIN.chars().count();
    let mut parts = Vec::new();
    let mut begin = 0;
    for part in within.split(WITHIN) {
        let end = begin + part.chars().count();
        let marks = marks.iter().filter(|mark| (begin..end).contains(mark));
        parts.push((
            Cow::Borrowed(part),
            marks.map(|mark| mark - begin).collect::<Vec<_>>(),
        ));
        begin = end + apart;
    }
    let excess = |parts: &[(Cow<'_, str>, Vec<usize>)]| {
        let parts = parts.iter().map(|(part, _)| part.chars().count() + apart);
        (parts.sum::<usize>() + own_length).saturating_sub(room)
    };
    let mut at = 0;
    while at < parts.len() && excess(&parts) > 0 {
        match parts[at].1.is_empty() {
            false => at += 1,
            // One mark stands for several.
            true if at > 0 && parts[at - 1].0 == REST => {
                parts.remove(at);
            }
            true => {
                parts[at].0 = Cow::Borrowed(REST);
                at += 1;
            }
        }
    }
    while excess(&parts) > 0 {
        let Some(at) = parts.iter().position(|(_, marks)| marks.is_empty()) else {
            break;
        };
        parts.remove(at);
    }
    let mut missing = excess(&parts);
    for (part, marks) in &mut parts {
        if missing == 0 {
            break;
        }
        let length = part.chars().count();
        let trim = |outside: usize, missing: &mut usize| {
            let saved = outside.saturating_sub(1).min(*missing);
            *missing -= saved;
            saved + usize::from(saved > 0)
        };
        let right = trim(length - marks[marks.len() - 1] - 1, &mut missing);
        let left = trim(marks[0], &mut missing);
        if left + right == 0 {
            continue;
        }
        let leading = if left > 0 { REST } else { "" };
        let trailing = if right > 0 { REST } else { "" };
        let middle: String = part
            .chars()
            .skip(left)
            .take(length - left - right)
            .collect();
        *part = Cow::Owned(format!("{leading}{middle}{trailing}"));
        for mark in marks {
            *mark = *mark - left + leading.chars().count();
        }
    }
    let own_marks = marks.iter().filter(|mark| **mark >= begin);
    let own_marks = own_marks.map(|mark| mark - begin);
    let (mut places, mut length) = (Vec::new(), 0);
    for (part, marks) in &parts {
        places.extend(marks.iter().map(|mark| length + mark));
        length += part.chars().count() + apart;
    }
    places.extend(own_marks.map(|mark| length + mark));
    let within: Vec<_> = parts.iter().map(|(part, _)| part.as_ref()).collect();
    (joined(&within, own), places)
}

/// The part of a command that matched, and the places of it there.
fn excerpt(command: &str, marks: &[usize]) -> (String, Vec<usize>) {
    let first = marks.first().copied().unwrap_or_default();
    let length = command.chars().count();
    let start = match length <= EXCERPT {
        true => 0,
        false => first.saturating_sub(EXCERPT / 4).min(length - EXCERPT),
    };
    let end = (start + EXCERPT).min(length);
    let cut = |cut: bool| if cut { REST } else { "" };
    let shown: String = command.chars().skip(start).take(end - start).collect();
    let before = cut(start > 0).chars().count();
    let marks = marks.iter().filter(|at| (start..end).contains(at));
    (
        format!("{}{shown}{}", cut(start > 0), cut(end < length)),
        marks.map(|at| at - start + before).collect(),
    )
}

/// Not by its letters alone.
fn as_written(mut pattern: Pattern) -> Pattern {
    for atom in &mut pattern.atoms {
        if atom.kind == AtomKind::Fuzzy {
            atom.kind = AtomKind::Substring;
        }
    }
    pattern
}

/// A word that is not to be there.
fn is_not(word: &str) -> bool {
    word.len() > 1 && word.starts_with('!')
}

fn quiet(text: String) -> Span {
    Span::new(text, Tone::Muted)
}

/// The rows each of some is in, by their labels, from how deep each is.
pub(crate) fn within<'a>(rows: impl IntoIterator<Item = (usize, &'a str)>) -> Vec<Vec<String>> {
    let mut path: Vec<String> = Vec::new();
    rows.into_iter()
        .map(|(depth, label)| {
            path.truncate(depth);
            let within = path.clone();
            path.push(label.to_owned());
            within
        })
        .collect()
}

/// Parts of a label, each with whether its characters matched.
pub fn marked(label: &[Span], marks: &[usize]) -> Vec<(Span, bool)> {
    let mut parts: Vec<(Span, bool)> = Vec::new();
    let mut place = 0;
    for span in label {
        let mut new = true;
        for character in span.text.chars() {
            let matched = marks.binary_search(&place).is_ok();
            place += 1;
            match parts.last_mut() {
                Some((last, same)) if !new && *same == matched => {
                    last.text.to_mut().push(character)
                }
                _ => parts.push((Span::new(String::from(character), span.tone), matched)),
            }
            new = false;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span::new(text.to_owned(), Tone::Idle)
    }

    fn row(within: &[&str], name: &str) -> Text {
        Text {
            within: within.iter().map(|row| (*row).to_owned()).collect(),
            label: vec![span(name)],
            ..Text::default()
        }
    }

    /// What is found, with what matched in brackets.
    fn found(query: &str, rows: &[Text]) -> Vec<String> {
        let query = Query::new(query).expect("words");
        let hits = query.find(rows.iter().cloned().enumerate()).into_iter();
        hits.map(|hit| told(&hit.label, &hit.marks)).collect()
    }

    /// A label with what matched in brackets.
    fn told(label: &[Span], marks: &[usize]) -> String {
        let parts = marked(label, marks).into_iter();
        let part = |(span, matched): (Span, bool)| match matched {
            true => format!("[{}]", span.text),
            false => span.text.into_owned(),
        };
        parts.map(part).collect()
    }

    #[test]
    fn letters_are_found_in_their_order() {
        let rows = [
            row(&[], "acme/api"),
            row(&[], "acme/storefront"),
            row(&[], "robin/recipes"),
        ];
        assert_eq!(found("stf", &rows), ["acme/[st]ore[f]ront"]);
        assert_eq!(found("api", &rows), ["acme/[api]"]);
        assert!(found("zq", &rows).is_empty());
        // Capital letters match only themselves.
        assert_eq!(found("acme", &rows).len(), 2);
        assert!(found("ACME", &rows).is_empty());
    }

    #[test]
    fn all_words_match_in_any_order_and_in_every_way_fzf_has() {
        let rows = [
            row(&["acme/storefront", "checkout-flow"], "bun"),
            row(&["acme/api"], "bun"),
            row(&["acme/api"], "bunyan"),
        ];
        assert_eq!(
            found("bun store", &rows),
            ["acme/[store]front › checkout-flow › [bun]"]
        );
        assert_eq!(found("^bun$", &rows).len(), 2);
        // Letters of a word are all in one row.
        assert!(found("storebun", &rows).is_empty());
        assert_eq!(found("bun !yan", &rows).len(), 2);
        assert_eq!(
            found("bun !bny", &rows).len(),
            3,
            "not by its letters alone"
        );
        assert_eq!(found("bun !api", &rows).len(), 1, "nor in what it is in");
        assert_eq!(found("!api", &rows).len(), 1);
        assert_eq!(found("storefront 'bun", &rows).len(), 1);
        assert_eq!(found("'bny", &rows), [""; 0]);
        assert_eq!(found("bny", &rows).len(), 1);
    }

    #[test]
    fn names_come_before_places_and_places_before_commands() {
        let rows = [
            Text {
                command: Some("/usr/bin/node vite --port 3000".into()),
                ..row(&["acme/api"], "node")
            },
            row(&["tools/vite"], "zsh"),
            row(&["acme/web"], "vite"),
        ];
        assert_eq!(
            found("vite", &rows),
            [
                "acme/web › [vite]",
                "tools/[vite] › zsh",
                "acme/api › node  /usr/bin/node [vite] --port 3000",
            ]
        );
        // Letters alone are in most commands.
        assert!(found("vt", &rows[..1]).is_empty());
        assert_eq!(found("port 3000", &rows).len(), 1);
    }

    #[test]
    fn the_outer_one_of_two_that_match_as_well_is_marked() {
        let rows = [row(&["node", "node"], "esbuild")];
        assert_eq!(found("node", &rows), ["[node] › node › esbuild"]);
    }

    #[test]
    fn what_did_not_match_is_left_out_as_far_as_there_is_no_room() {
        let deep = ["acme/storefront", "~/code", "checkout-flow", "claude"];
        let rows = [row(&deep, "bun")];
        let fitted = |query: &str, room: usize| {
            let hits = Query::new(query)
                .expect("words")
                .find(rows.iter().cloned().enumerate());
            let (label, marks) = fitted(&hits[0].label, &hits[0].marks, room);
            told(&label, &marks)
        };
        for (query, room, expected) in [
            (
                "check",
                55,
                "acme/storefront › ~/code › [check]out-flow › claude › bun",
            ),
            ("check", 54, "… › ~/code › [check]out-flow › claude › bun"),
            ("check", 40, "… › [check]out-flow › claude › bun"),
            ("check", 31, "… › [check]out-flow › … › bun"),
            ("check", 13, "[check]o… › bun"),
            ("acme bun", 30, "[acme]/storefront › … › [bun]"),
            ("bun", 10, "… › [bun]"),
        ] {
            assert_eq!(fitted(query, room), expected, "{query} in {room}");
        }
        let alone = [Span {
            text: "firefox".into(),
            tone: Tone::Idle,
        }];
        let cut = super::fitted(&alone, &[1], 3);
        assert_eq!(cut, (alone.to_vec(), vec![1]), "nothing is around it");
    }

    #[test]
    fn the_part_of_a_command_that_matched_is_told() {
        let long = format!("/usr/bin/node {} needle {}", "x".repeat(90), "y".repeat(90));
        let rows = [Text {
            command: Some(long),
            ..row(&["acme"], "node")
        }];
        let found = found("needle", &rows);
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("acme › node  …xxx"), "{found:?}");
        assert!(found[0].contains("x [needle] y"), "{found:?}");
        assert!(found[0].ends_with("y…"), "{found:?}");
        assert!(found[0].chars().count() < 70);
        // At its end there is no more of it.
        let (end, marks) = excerpt(&format!("{}end", "x".repeat(90)), &[90, 91, 92]);
        assert!(end.starts_with('…') && end.ends_with("xend"), "{end}");
        assert_eq!(marks, [46, 47, 48]);
    }

    #[test]
    fn the_end_of_a_text_is_found_in_every_alphabet() {
        let rows = [row(&[], "café-menü"), row(&["a"], "bunyan")];
        for query in ["'menü", "menü$", "^café-menü$", "'nü"] {
            assert_eq!(found(query, &rows).len(), 1, "{query}");
        }
        assert_eq!(found("a 'yan", &rows).len(), 1);
    }

    #[test]
    fn a_process_is_found_by_its_number() {
        let rows = [Text {
            pid: Some(4242),
            ..row(&["acme/web"], "vite")
        }];
        assert_eq!(found("4242", &rows), ["acme/web › vite  [4242]"]);
        assert!(found("4343", &rows).is_empty());
    }

    #[test]
    fn rows_that_match_as_well_stay_in_their_order() {
        let rows = [row(&["b"], "zsh"), row(&["a"], "zsh"), row(&["c"], "zsh")];
        assert_eq!(found("zsh", &rows), ["b › [zsh]", "a › [zsh]", "c › [zsh]"]);
    }

    #[test]
    fn nothing_is_looked_for_without_words() {
        assert!(Query::new("").is_none());
        assert!(Query::new("  ").is_none());
    }

    #[test]
    fn rows_are_in_those_less_deep_before_them() {
        let rows = [(0, "a"), (1, "b"), (2, "c"), (1, "d"), (0, "e")];
        let found: Vec<_> = within(rows).iter().map(|row| row.join("/")).collect();
        assert_eq!(found, ["", "a", "a/b", "a", ""]);
    }

    #[test]
    fn parts_of_a_label_keep_their_tones() {
        let label = [
            span("ab"),
            Span {
                text: "ç d".into(),
                tone: Tone::Muted,
            },
        ];
        let parts = marked(&label, &[1, 2, 4]);
        let parts: Vec<_> = parts
            .iter()
            .map(|(span, matched)| (span.as_str(), span.tone, *matched))
            .collect();
        assert_eq!(
            parts,
            [
                ("a", Tone::Idle, false),
                ("b", Tone::Idle, true),
                ("ç", Tone::Muted, true),
                (" ", Tone::Muted, false),
                ("d", Tone::Muted, true),
            ]
        );
    }
}
