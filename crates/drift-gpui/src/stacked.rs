//! Tables on a phone. One whose cells are short stays a table; one with a long text in it would be a sliver of a
//! column, or a line read by swiping, so each of its rows is written as lines of its own, each named by its column.

use std::borrow::Cow;

/// The longest cell, in characters, a table keeps on a phone: about two lines of one column.
const LONG: usize = 60;

/// `text`, Markdown, as this window has room to draw it.
pub fn fitted(text: &str) -> Cow<'_, str> {
    if crate::design::slim() {
        tables(text)
    } else {
        text.into()
    }
}

/// `text` with its tables of long texts written as lines.
fn tables(text: &str) -> Cow<'_, str> {
    if !text.contains("-|") && !text.contains("|-") && !text.contains("- |") && !text.contains("| -") {
        return text.into();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<Cow<str>> = Vec::with_capacity(lines.len());
    let mut fence = None;
    let mut changed = false;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        fence = fenced(fence, line);
        let columns = lines.get(at + 1).filter(|_| fence.is_none()).and_then(|under| {
            let head = cells(line);
            (line.contains('|') && ruled(under) == Some(head.len())).then_some(head)
        });
        let Some(head) = columns else {
            out.push(line.into());
            at += 1;
            continue;
        };

        let end = (at + 2..lines.len())
            .find(|&row| !lines[row].contains('|'))
            .unwrap_or(lines.len());
        let rows: Vec<Vec<&str>> = lines[at + 2..end].iter().map(|row| cells(row)).collect();
        if rows.iter().flatten().any(|cell| cell.chars().count() > LONG) {
            changed = true;
            out.push(written(&head, &rows).into());
        } else {
            out.extend(lines[at..end].iter().map(|line| Cow::from(*line)));
        }
        at = end;
    }

    if changed { out.join("\n").into() } else { text.into() }
}

/// The fence of code `line` leaves open, `open` being the one it is in.
fn fenced<'a>(open: Option<&'a str>, line: &'a str) -> Option<&'a str> {
    let line = line.trim();
    match open {
        Some(mark) => (!line.starts_with(mark)).then_some(mark),
        None => ["```", "~~~"].into_iter().find(|mark| line.starts_with(mark)),
    }
}

/// How many columns the line under a table's head sets, or `None` when it is not one.
fn ruled(line: &str) -> Option<usize> {
    let marks = cells(line);
    let rule = |mark: &&str| {
        let dashes = mark.trim_start_matches(':').trim_end_matches(':');
        !dashes.is_empty() && dashes.bytes().all(|byte| byte == b'-')
    };

    (line.contains('|') && marks.iter().all(rule)).then_some(marks.len())
}

/// A row's cells, split at each `|` that is not escaped.
fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut found = Vec::new();
    let (mut start, mut escaped) = (0, false);
    for (index, character) in line.char_indices() {
        if character == '|' && !escaped {
            found.push(line[start..index].trim());
            start = index + 1;
        }
        escaped = character == '\\' && !escaped;
    }
    if !line[start..].trim().is_empty() {
        found.push(line[start..].trim());
    }

    found
}

/// The rows, each its cells one under another after their columns' names, with a rule between two.
fn written(head: &[&str], rows: &[Vec<&str>]) -> String {
    let row = |row: &Vec<&str>| {
        let named = row.iter().zip(head).filter(|(cell, _)| !cell.is_empty());
        let lines: Vec<String> = named.map(|(cell, name)| line(name, cell)).collect();
        lines.join("\n\n")
    };
    let rows: Vec<String> = rows.iter().map(row).collect();

    format!("\n{}\n", rows.join("\n\n---\n\n"))
}

fn line(name: &str, cell: &str) -> String {
    // Only a table needs its `|` escaped.
    let cell = cell.replace("\\|", "|");
    match name {
        "" => cell,
        name if name.contains(['*', '_', '`']) => format!("{name}: {cell}"),
        name => format!("**{name}:** {cell}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "a text long enough that a phone would have to give it a column of its own to read";

    #[test]
    fn a_table_of_long_texts_is_written_a_row_at_a_time() {
        let table = format!("Before\n\n| File | `Why` |\n|:--|---|\n| a.rs | {WORDS} |\n| b \\| c | |\nAfter");

        assert_eq!(
            tables(&table),
            format!("Before\n\n\n**File:** a.rs\n\n`Why`: {WORDS}\n\n---\n\n**File:** b | c\n\nAfter")
        );
    }

    #[test]
    fn short_tables_and_everything_else_stay_as_they_are() {
        let short = "| Run | Before |\n|---|---|\n| 1 | 5.2% |";
        let fenced = format!("```\n| a | b |\n|---|---|\n| 1 | {WORDS} |\n```");
        let prose = format!("either a | b\n{WORDS} |- no table");
        for text in [short, &fenced, &prose] {
            assert!(matches!(tables(text), Cow::Borrowed(kept) if kept == text), "{text}");
        }
    }

    #[test]
    fn a_table_still_being_written_is_drawn_as_far_as_it_goes() {
        let head = "| File | Why |\n|---|---|";
        assert_eq!(tables(head), head);
        assert_eq!(
            tables(&format!("{head}\n| a.rs | {WORDS}")),
            format!("\n**File:** a.rs\n\n**Why:** {WORDS}\n")
        );
    }
}
