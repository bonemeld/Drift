//! Markdown made ready to draw. A line ends where its writer ended it, a tag nothing closes and a lone large number are
//! shown as written, and what a person typed keeps the marks that people paste by accident as they are.

use std::borrow::Cow;

use crate::stacked::fitted;

/// Prompts from here on are pasted output more often than prose, and are shown exactly as they are.
const LONG: usize = 2000;
const TALL: usize = 40;

/// The tags that need no closing.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

/// The marks kept from meaning anything in what a person typed, as the entities that stand for them.
const KEPT: [(char, &str); 8] = [
    ('\\', "&#92;"),
    ('*', "&#42;"),
    ('_', "&#95;"),
    ('~', "&#126;"),
    ('-', "&#45;"),
    ('=', "&#61;"),
    ('#', "&#35;"),
    ('<', "&lt;"),
];

/// What a model wrote.
pub fn written(text: &str) -> String {
    let text = outside_code(text, |prose| closed_tags(&ended_paths(prose)));
    broken(&fitted(&numbered(&text)))
}

/// What a person typed: code, lists, tables and links are drawn, and all else is as it was typed.
pub fn typed(text: &str) -> String {
    let text = outside_code(text, |prose| {
        let prose = prose.replace('\\', "&#92;").replace('<', "&lt;");
        prose.split('\n').map(literal).collect::<Vec<_>>().join("\n")
    });
    broken(&fitted(&numbered(&text)))
}

/// A document someone keeps as a file.
pub fn document(text: &str) -> String {
    broken(&fitted(text))
}

/// Whether a typed prompt is too long to be read as prose.
pub fn pasted(text: &str) -> bool {
    text.lines().nth(TALL).is_some() || text.chars().nth(LONG - 1).is_some()
}

/// What the fence of a paste is called, which has no corner with a language and Copy.
pub const PASTE: &str = "drift-paste";

/// `text` in a fence nothing in it closes.
pub fn verbatim(text: &str) -> String {
    let mut fence = String::from("~~~");
    while text.contains(&fence) {
        fence.push('~');
    }
    format!("{fence}{PASTE}\n{text}\n{fence}")
}

/// `source`, made by `typed`, as it was typed, and where byte `at` of it then is.
pub fn plain(source: &str, at: usize) -> (Cow<'_, str>, usize) {
    if !source.contains('&') {
        return (source.into(), at);
    }
    let mut plain = String::with_capacity(source.len());
    let (mut rest, mut place) = (source, at);
    while let Some(next) = rest.chars().next() {
        let entity = KEPT.iter().find(|(_, entity)| rest.starts_with(entity));
        let (letter, taken) = entity.map_or((next, next.len_utf8()), |(mark, entity)| (*mark, entity.len()));
        if source.len() - rest.len() < at {
            place = plain.len() + letter.len_utf8();
        }
        plain.push(letter);
        rest = &rest[taken..];
    }
    if at == 0 {
        place = 0;
    }
    (plain.into(), place)
}

/// The fence line `line` opens: its mark, how many of them, and what follows.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let inner = line.trim_start_matches(' ');
    let mark = inner.chars().next().filter(|mark| matches!(mark, '`' | '~'))?;
    let after = inner.trim_start_matches(mark);
    let length = inner.len() - after.len();
    (line.len() - inner.len() <= 3 && length >= 3).then_some((mark, length, after))
}

/// Which of `lines` are in a fence of code or are the fence.
fn in_code<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<bool> {
    let mut open: Option<(char, usize)> = None;
    let code = lines.map(|line| match (open, fence(line)) {
        (Some((mark, length)), Some((closing, count, after))) => {
            if closing == mark && count >= length && after.trim().is_empty() {
                open = None;
            }
            true
        }
        (Some(_), None) => true,
        (None, Some((mark, length, after))) if mark == '~' || !after.contains('`') => {
            open = Some((mark, length));
            true
        }
        (None, _) => false,
    });
    code.collect()
}

/// `text` with `change` made to what is neither in a fence nor in a span of code.
fn outside_code(text: &str, change: impl Fn(&str) -> String) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let code = in_code(lines.iter().map(|line| line.trim_end_matches('\n')));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < lines.len() {
        let end = (at..lines.len())
            .find(|&line| code[line] != code[at])
            .unwrap_or(lines.len());
        let run = lines[at..end].concat();
        match code[at] {
            true => out.push_str(&run),
            false => outside_spans(&run, &change, &mut out),
        }
        at = end;
    }
    out
}

fn outside_spans(text: &str, change: &impl Fn(&str) -> String, out: &mut String) {
    let ticks = |from: usize| text[from..].bytes().take_while(|byte| *byte == b'`').count();
    let (mut start, mut at) = (0, 0);
    while let Some(tick) = text[at..].find('`').map(|found| at + found) {
        let count = ticks(tick);
        let mut close = tick + count;
        let end = loop {
            let Some(next) = text[close..].find('`').map(|found| close + found) else {
                break None;
            };
            let closing = ticks(next);
            if closing == count {
                break Some(next + closing);
            }
            close = next + closing;
        };
        at = end.unwrap_or(tick + count);
        if end.is_some() {
            out.push_str(&change(&text[start..tick]));
            out.push_str(&text[tick..at]);
            start = at;
        }
    }
    out.push_str(&change(&text[start..]));
}

/// A line of a typed prompt, with the marks that would make a quote, a heading, a rule or emphasis of it kept.
fn literal(line: &str) -> String {
    let indent = line.len() - line.trim_start().len();
    let (space, rest) = line.split_at(indent);
    let hashes = rest.bytes().take_while(|byte| *byte == b'#').count();
    let heading = (1..=6).contains(&hashes) && rest[hashes..].chars().next().is_none_or(char::is_whitespace);
    let ruled = !rest.trim().is_empty()
        && rest
            .chars()
            .all(|mark| matches!(mark, '-' | '=' | '*' | '_') || mark.is_whitespace());
    let (first, rest) = match rest.chars().next().filter(|_| indent <= 3) {
        Some('>') => ("&gt;", &rest[1..]),
        Some('#') if heading => ("&#35;", &rest[1..]),
        Some(mark) if ruled => (entity(mark), &rest[1..]),
        _ => ("", rest),
    };

    let mut out = format!("{space}{first}");
    let mut from = 0;
    while let Some(address) = address(rest, from) {
        out.push_str(&unemphatic(&rest[from..address.start]));
        out.push_str(&rest[address.clone()]);
        from = address.end;
    }
    out.push_str(&unemphatic(&rest[from..]));
    out
}

fn entity(mark: char) -> &'static str {
    let known = KEPT.iter().find(|(kept, _)| *kept == mark);
    known.map_or("", |(_, entity)| entity)
}

/// The next web address in `text` from byte `from` on.
fn address(text: &str, from: usize) -> Option<std::ops::Range<usize>> {
    let starts = ["https://", "http://"]
        .into_iter()
        .filter_map(|scheme| text[from..].find(scheme));
    let start = from + starts.min()?;
    let ends = |letter: char| letter.is_whitespace() || matches!(letter, '<' | '>' | '"' | '\'' | ')' | ']');
    let end = text[start..].find(ends).map_or(text.len(), |length| start + length);
    Some(start..end)
}

fn unemphatic(text: &str) -> String {
    text.replace('*', "&#42;")
        .replace('_', "&#95;")
        .replace("~~", "&#126;&#126;")
}

/// The backslash that ends a path keeps from escaping the mark after it, as in `**C:\**`.
fn ended_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices('\\') {
        let word =
            text[..at].trim_end_matches(|letter: char| letter.is_ascii_alphanumeric() || "_ .()-".contains(letter));
        let named = text[..at].ends_with(':') || (word.len() < at && word.ends_with('\\'));
        if named && text[at + 1..].starts_with(['*', '_']) {
            out.push_str(&text[from..=at]);
            out.push('\\');
            from = at + 1;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// A numbered line that no neighbour goes on from, such as a sentence that starts with a year, is no list; lines one
/// under another that go up are one that leaves some out.
fn numbered(text: &str) -> Cow<'_, str> {
    let lines: Vec<&str> = text.split('\n').collect();
    let number = |line: &str| {
        let inner = line.trim_start_matches(' ');
        let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
        let after = inner[digits..].strip_prefix('.')?;
        let list = (1..=9).contains(&digits)
            && line.len() - inner.len() <= 3
            && !after.starts_with(|c: char| !c.is_whitespace());
        list.then(|| inner[..digits].parse::<u64>().ok()).flatten()
    };
    let code = in_code(lines.iter().copied());
    let found: Vec<(usize, u64)> = (0..lines.len())
        .filter(|line| !code[*line])
        .filter_map(|line| Some((line, number(lines[line])?)))
        .collect();
    let lone = |at: usize| {
        let (line, value) = found[at];
        let goes_on = |(first, low): (usize, u64), (second, high): (usize, u64)| {
            low + 1 == high || (first + 1 == second && low < high)
        };
        let before = at
            .checked_sub(1)
            .is_some_and(|before| goes_on(found[before], (line, value)));
        let after = found.get(at + 1).is_some_and(|next| goes_on((line, value), *next));
        value > 1 && !before && !after
    };
    let lone: Vec<usize> = (0..found.len()).filter(|at| lone(*at)).map(|at| found[at].0).collect();
    if lone.is_empty() {
        return text.into();
    }
    let lines = lines.iter().enumerate().map(|(at, line)| match lone.contains(&at) {
        true => line.replacen('.', "\\.", 1),
        false => line.to_string(),
    });
    lines.collect::<Vec<_>>().join("\n").into()
}

/// A tag in a text: where it is, what it is called, and whether it closes.
struct Tag<'a> {
    start: usize,
    end: usize,
    name: &'a str,
    closing: bool,
    matched: bool,
}

/// The tags in `text`, those that stand alone counted as matched.
fn tags(text: &str) -> Vec<Tag<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('<').map(|next| at + next) {
        at = start + 1;
        let inner = &text[at..];
        if inner.starts_with("!--") {
            let Some(length) = inner.find("-->") else { continue };
            at += length + 3;
            continue;
        }
        let (closing, name) = inner.strip_prefix('/').map_or((false, inner), |name| (true, name));
        let Some(length) = inner.find(['>', '\n']).filter(|end| inner[*end..].starts_with('>')) else {
            continue;
        };
        if !name.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            continue;
        }
        let ends = name.find(|letter: char| !(letter.is_alphanumeric() || matches!(letter, '_' | ':' | '-')));
        let name = &name[..ends.unwrap_or(name.len())];
        let alone = VOID.iter().any(|void| void.eq_ignore_ascii_case(name)) || inner[..length].ends_with('/');
        at += length + 1;
        found.push(Tag {
            start,
            end: at,
            name,
            closing,
            matched: alone,
        });
    }
    found
}

/// The tags nothing closes, or that close nothing, as text: `Vec<T>` is no page.
fn closed_tags(text: &str) -> String {
    let mut tags = tags(text);
    let mut open: Vec<usize> = Vec::new();
    for at in 0..tags.len() {
        if tags[at].matched {
            continue;
        }
        if !tags[at].closing {
            open.push(at);
            continue;
        }
        let same = |opener: &usize| tags[*opener].name.eq_ignore_ascii_case(tags[at].name);
        if let Some(place) = open.iter().rposition(same) {
            let opener = open.remove(place);
            tags[opener].matched = true;
            tags[at].matched = true;
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for tag in tags.iter().filter(|tag| !tag.matched) {
        out.push_str(&text[from..tag.start]);
        out.push_str(&text[tag.start..tag.end].replace('<', "&lt;").replace('>', "&gt;"));
        from = tag.end;
    }
    out.push_str(&text[from..]);
    out
}

/// Two spaces before each line's end, which Markdown keeps as an end; code is left alone.
fn broken(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let code = in_code(lines.iter().copied());
    let last = lines.len() - 1;
    let lines = lines.iter().zip(code).enumerate().map(|(at, (line, code))| {
        let plain = at == last || code || line.trim().is_empty() || line.ends_with("  ") || line.ends_with('\\');
        if plain { line.to_string() } else { format!("{line}  ") }
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_marks_stay_as_they_were_typed() {
        for (text, drawn) in [
            (
                r"Open \\server\share\folder",
                "Open &#92;&#92;server&#92;share&#92;folder",
            ),
            ("> quoted", "&gt; quoted"),
            (">> continued", "&gt;> continued"),
            ("# comment", "&#35; comment"),
            ("#!/bin/sh", "#!/bin/sh"),
            ("-----", "&#45;----"),
            ("=====", "&#61;===="),
            (
                "snake_case_name and *glob*",
                "snake&#95;case&#95;name and &#42;glob&#42;",
            ),
            ("~~kept~~", "&#126;&#126;kept&#126;&#126;"),
            ("<rewrite />", "&lt;rewrite />"),
            ("see https://example.test/a_b?id=4", "see https://example.test/a_b?id=4"),
        ] {
            assert_eq!(typed(text), drawn, "{text}");
        }
    }

    #[test]
    fn typed_code_and_tables_are_drawn() {
        let fence = "```powershell\n> $value = 1\n-----\n```";
        assert_eq!(typed(fence), fence);
        assert_eq!(typed(r"`\\server\share` and *x*"), r"`\\server\share` and &#42;x&#42;");
        let table = "| Name | State |\n| --- | --- |\n| a_b | ok |";
        assert_eq!(typed(table), "| Name | State |  \n| --- | --- |  \n| a&#95;b | ok |");
        assert_eq!(typed("- one\n- two"), "- one  \n- two");
    }

    #[test]
    fn what_was_typed_is_read_back_with_its_place() {
        let drawn = typed(r"C:\work\my_file.rs");
        let at = drawn.find("file").unwrap_or_default();
        let (plain, place) = plain(&drawn, at);
        assert_eq!((&*plain, &plain[place..]), (r"C:\work\my_file.rs", "file.rs"));
        assert_eq!(super::plain("no marks", 3), ("no marks".into(), 3));
    }

    #[test]
    fn lines_end_where_they_ended_outside_code() {
        assert_eq!(written("one\ntwo\n\nthree"), "one  \ntwo  \n\nthree");
        assert_eq!(written("a\n```\nb\nc\n```\nd"), "a  \n```\nb\nc\n```\nd");
        assert_eq!(written("kept  \nso"), "kept  \nso");
    }

    #[test]
    fn a_tag_nothing_closes_is_text() {
        assert_eq!(written("a Vec<T> of them"), "a Vec&lt;T&gt; of them");
        assert_eq!(written("<b>bold</b> and<br>on"), "<b>bold</b> and<br>on");
        assert_eq!(written("`Vec<T>` stays"), "`Vec<T>` stays");
        assert_eq!(written("a </p> alone, 1 < 2"), "a &lt;/p&gt; alone, 1 < 2");
    }

    #[test]
    fn a_lone_number_is_no_list() {
        assert_eq!(written("20456. it"), "20456\\. it");
        assert_eq!(written("3500000."), "3500000\\.");
        assert_eq!(written("1. one\n2. two"), "1. one  \n2. two");
        assert_eq!(written("11. one\n15. two"), "11. one  \n15. two");
        assert_eq!(written("1. one\nnote\n20456. it"), "1. one  \nnote  \n20456\\. it");
        assert_eq!(written("4. four\n5. five"), "4. four  \n5. five");
    }

    #[test]
    fn a_path_that_ends_in_a_backslash_keeps_its_emphasis() {
        assert_eq!(written(r"on **C:\** now"), r"on **C:\\** now");
        assert_eq!(written(r"in **C:\My Code\** now"), r"in **C:\My Code\\** now");
        assert_eq!(written(r"a \* star"), r"a \* star");
    }

    #[test]
    fn long_pastes_are_shown_exactly() {
        assert!(!pasted("a short one") && pasted(&"x".repeat(LONG)) && pasted(&"line\n".repeat(TALL + 1)));
        assert_eq!(verbatim("a\n~~~\nb"), "~~~~drift-paste\na\n~~~\nb\n~~~~");
    }
}
