//! `---` blocks at the top of a Markdown file: `key: value` lines, plus the YAML list and map shapes
//! agent files use for `tools`. Enough for agents, commands and skills.

use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq)]
pub struct Document {
    pub fields: BTreeMap<String, String>,
    /// Indented lines under a key with no value of its own: `- item` lines, or `name: true|false` lines.
    nested: BTreeMap<String, Vec<String>>,
    pub body: String,
}

impl Document {
    pub fn field(&self, key: &str) -> Option<String> {
        let raw = self.fields.get(key)?;
        let value = match raw.as_str() {
            block if block_scalar(block) => self.block(key, block.starts_with('>')),
            _ => plain(raw),
        };

        Some(value).filter(|value| !value.is_empty())
    }

    /// A YAML block scalar's indented lines: folded into one line per paragraph (`>`) or kept as written (`|`).
    fn block(&self, key: &str, folded: bool) -> String {
        let lines = self.nested.get(key).map(Vec::as_slice).unwrap_or_default();
        let indent = lines
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);
        let lines = lines
            .iter()
            .map(|line| if line.trim().is_empty() { "" } else { &line[indent..] });
        if !folded {
            return lines.collect::<Vec<_>>().join("\n").trim_end().to_string();
        }

        let mut text = String::new();
        for line in lines {
            match (line.is_empty(), text.is_empty() || text.ends_with('\n')) {
                (true, _) => text.push('\n'),
                (false, true) => text.push_str(line),
                (false, false) => {
                    text.push(' ');
                    text.push_str(line);
                }
            }
        }
        text.trim_end().to_string()
    }

    /// A list given inline (`a, b` or `[a, b]`), as `- item` lines, or as a `name: true|false` map,
    /// where a false entry comes back as `!name`.
    pub fn list(&self, key: &str) -> Option<Vec<String>> {
        if let Some(items) = self.nested.get(key) {
            return Some(
                items
                    .iter()
                    .filter_map(|item| entry(item.trim().strip_prefix("- ").unwrap_or(item.trim())))
                    .collect(),
            );
        }

        let inline = self.field(key)?;
        let inner = inline
            .trim()
            .trim_start_matches(['[', '{'])
            .trim_end_matches([']', '}']);

        Some(inner.split(',').filter_map(entry).collect())
    }

    /// The indented lines under a key that has no value of its own, as written.
    pub fn nested(&self, key: &str) -> Option<&[String]> {
        self.nested.get(key).map(Vec::as_slice)
    }
}

pub fn parse(text: &str) -> Document {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let Some(rest) = text.strip_prefix("---\n") else {
        return Document {
            body: text,
            ..Document::default()
        };
    };

    let Some((head, body)) = rest.split_once("\n---") else {
        return Document {
            body: text,
            ..Document::default()
        };
    };
    let mut doc = Document {
        body: body.trim_start_matches('-').trim_start_matches('\n').to_string(),
        ..Document::default()
    };
    let mut open: Option<String> = None;
    for line in head.lines() {
        let indented = line.starts_with([' ', '\t']);
        // A blank line inside a block scalar is a paragraph break; anywhere else it is nothing.
        let in_block = open
            .as_ref()
            .is_some_and(|key| doc.fields.get(key).is_some_and(|value| block_scalar(value)));
        match (indented || (in_block && line.trim().is_empty()), &open) {
            (true, Some(key)) => {
                doc.nested.entry(key.clone()).or_default().push(line.to_string());
            }
            _ => {
                let Some((key, value)) = line.split_once(':') else {
                    continue;
                };
                let (key, value) = (key.trim().to_string(), value.trim().to_string());
                open = (value.is_empty() || block_scalar(&value)).then(|| key.clone());
                doc.fields.insert(key, value);
            }
        }
    }

    doc
}

/// One list or map entry: `name`, or in a map `name: false` (as `!name`). A map's `name: true`
/// changes nothing, as in opencode, where it only leaves the tool on.
fn entry(text: &str) -> Option<String> {
    let (name, flag) = match text.split_once(':') {
        Some((name, flag)) => (name, Some(flag.trim())),
        None => (text, None),
    };
    let name = unquote(name.trim());
    match flag {
        _ if name.is_empty() => None,
        Some("false") => Some(format!("!{name}")),
        Some(_) => None,
        None => Some(name.to_string()),
    }
}

/// A value that says its text follows on the indented lines below: `>` folds them, `|` keeps them.
fn block_scalar(value: &str) -> bool {
    matches!(value, ">" | ">-" | ">+" | "|" | "|-" | "|+")
}

/// A plain or quoted value as YAML reads it: a double-quoted one with its escapes undone, a single-quoted one with
/// its doubled quotes.
fn plain(raw: &str) -> String {
    let quoted = |mark: char| raw.len() >= 2 && raw.starts_with(mark) && raw.ends_with(mark);
    if quoted('"') {
        return raw[1..raw.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\");
    }
    if quoted('\'') {
        return raw[1..raw.len() - 1].replace("''", "'");
    }

    raw.to_string()
}

/// A value without the quotes around it.
pub fn unquote(text: &str) -> &str {
    text.trim_matches(|character| character == '"' || character == '\'')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields_and_body() {
        let doc = parse("---\nname: x\ndescription: \"Does things: well\"\n---\n\nBody here.\n");
        assert_eq!(doc.field("name").as_deref(), Some("x"));
        assert_eq!(doc.field("description").as_deref(), Some("Does things: well"));
        assert_eq!(doc.body, "Body here.\n");
        assert_eq!(parse("no front matter").body, "no front matter");
        assert_eq!(parse("---\nname: x\n---").body, "");
    }

    #[test]
    fn block_scalars_fold_or_keep_their_lines_and_quoted_values_lose_their_escapes() {
        let doc = parse(concat!(
            "---\n",
            "description: >-\n  One line\n  goes on.\n\n  Next paragraph.\n",
            "literal: |\n  a\n    b\n",
            "quoted: \"Say \\\"hi\\\" now\"\n",
            "---\n",
        ));

        assert_eq!(
            doc.field("description").as_deref(),
            Some("One line goes on.\nNext paragraph.")
        );
        assert_eq!(doc.field("literal").as_deref(), Some("a\n  b"));
        assert_eq!(doc.field("quoted").as_deref(), Some("Say \"hi\" now"));
    }

    #[test]
    fn lists_come_inline_as_items_or_as_a_map() {
        let list = |head: &str| parse(&format!("---\n{head}\n---\nbody")).list("tools");
        assert_eq!(list("tools: Read, Grep"), Some(vec!["Read".into(), "Grep".into()]));
        assert_eq!(
            list("tools: [read, \"grep\"]"),
            Some(vec!["read".into(), "grep".into()])
        );
        assert_eq!(
            list("tools:\n  - read\n  - grep\nmodel: x"),
            Some(vec!["read".into(), "grep".into()])
        );
        assert_eq!(
            list("tools:\n  write: false\n  bash: true"),
            Some(vec!["!write".into()]),
            "true only leaves a tool on"
        );
        assert_eq!(list("tools: []"), Some(vec![]));
        assert_eq!(list("tools: { write: false }"), Some(vec!["!write".into()]));
        assert_eq!(list("model: x"), None);
        assert_eq!(
            parse("---\ntools:\n  - read\nmodel: x\n---\n")
                .field("model")
                .as_deref(),
            Some("x"),
            "a list ends at the next key"
        );
    }
}
