//! A reply as it is read aloud: its prose without the Markdown, code blocks and tables named rather than read, and
//! file paths by their file's name.

use markdown::mdast::Node;
use markdown::{ParseOptions, to_mdast};

use crate::i18n::t;

/// The block an orchestrator ends each reply with, which is for the engine.
const STATUS: (&str, &str) = ("<orchestrator_status>", "</orchestrator_status>");

/// What to say for `reply`, a paragraph to a block; empty when it has no words.
pub fn prose(reply: &str) -> String {
    let Ok(document) = to_mdast(&without_status(reply), &ParseOptions::gfm()) else {
        return String::new();
    };
    let mut blocks = Vec::new();
    collect(&document, &mut blocks);
    blocks.join("\n\n")
}

fn without_status(reply: &str) -> String {
    let mut kept = String::new();
    let mut rest = reply;
    while let Some((before, status)) = rest.split_once(STATUS.0) {
        kept.push_str(before);
        rest = status.split_once(STATUS.1).map_or("", |(_, after)| after);
    }
    kept + rest
}

fn collect(node: &Node, blocks: &mut Vec<String>) {
    match node {
        Node::Paragraph(_) | Node::Heading(_) => {
            let mut said = String::new();
            inline(node, &mut said);
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            if !said.is_empty() {
                let ends = said.ends_with(['.', '!', '?', ':', ';']);
                blocks.push(if ends { said } else { said + "." });
            }
        }
        Node::Code(_) | Node::Math(_) => blocks.push(format!("{}.", t("drift.voice.read.code"))),
        Node::Table(_) => blocks.push(format!("{}.", t("drift.voice.read.table"))),
        _ => {
            for child in node.children().into_iter().flatten() {
                collect(child, blocks);
            }
        }
    }
}

fn inline(node: &Node, said: &mut String) {
    match node {
        Node::Text(text) => said.push_str(&spoken(&text.value)),
        Node::InlineCode(code) => said.push_str(&spoken(&code.value)),
        Node::InlineMath(math) => said.push_str(&math.value),
        Node::Image(image) => said.push_str(&image.alt),
        Node::Break(_) => said.push(' '),
        _ => {
            for child in node.children().into_iter().flatten() {
                inline(child, said);
            }
        }
    }
}

/// `text` with each path as its file's name and each address as its site.
fn spoken(text: &str) -> String {
    text.split_inclusive(char::is_whitespace).map(word).collect()
}

fn word(word: &str) -> String {
    let edge = |character: char| !character.is_alphanumeric() && !"/\\._-@".contains(character);
    let core = word.trim_matches(edge).trim_end_matches('.');
    if core.is_empty() {
        return word.to_string();
    }
    let name = match core.split_once("://") {
        Some((_, address)) => address.split(['/', '?', '#']).next().unwrap_or_default(),
        None => file_name(core),
    };
    word.replacen(core, name, 1)
}

/// The file a path names without its folders and line; anything else as it is.
fn file_name(text: &str) -> &str {
    let mut path = text;
    while let Some((before, line)) = path.rsplit_once(':')
        && !line.is_empty()
        && line.bytes().all(|byte| byte.is_ascii_digit())
    {
        path = before;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let folders = path.matches(['/', '\\']).count();
    let has_extension = name.rsplit_once('.').is_some_and(|(stem, kind)| {
        !stem.is_empty() && kind.len() <= 6 && kind.starts_with(|first: char| first.is_ascii_alphabetic())
    });
    match (folders, has_extension) {
        (_, true) => name,
        (2.., _) if !name.is_empty() => name,
        _ => text,
    }
}

/// `text` in pieces of at most `most` bytes, cut between paragraphs, else sentences, else words.
pub fn pieces(text: &str, most: usize) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    for paragraph in text.split("\n\n").filter(|paragraph| !paragraph.is_empty()) {
        match pieces.last_mut() {
            Some(last) if last.len() + 2 + paragraph.len() <= most => {
                last.push_str("\n\n");
                last.push_str(paragraph);
            }
            _ => cut(paragraph, most, &mut pieces),
        }
    }
    pieces
}

fn cut(paragraph: &str, most: usize, pieces: &mut Vec<String>) {
    let mut rest = paragraph;
    while rest.len() > most {
        let fits = &rest[..rest.floor_char_boundary(most)];
        let sentence = fits.rmatch_indices(['.', '!', '?']).map(|(at, _)| at + 1);
        let sentence = sentence.filter(|&at| rest[at..].starts_with(char::is_whitespace)).max();
        let at = sentence
            .or_else(|| fits.rfind(' ').filter(|&at| at > 0))
            .unwrap_or(fits.len());
        pieces.push(rest[..at].to_string());
        rest = rest[at..].trim_start();
    }
    if !rest.is_empty() {
        pieces.push(rest.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_is_read_as_prose() {
        let reply = "## What changed\n\nI **fixed** the _parser_ in [this file](https://a.b/c).\n\n\
                     - one item\n- [x] `run()` it\n\n> Quoted ~~text~~!\n\n---\n";
        assert_eq!(
            prose(reply),
            "What changed.\n\nI fixed the parser in this file.\n\none item.\n\nrun() it.\n\nQuoted text!"
        );
    }

    #[test]
    fn code_and_tables_are_named_and_the_status_is_left_out() {
        let reply = "See:\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
                     <orchestrator_status>\n{\"state\":\"done\"}\n</orchestrator_status>";
        assert_eq!(prose(reply), "See:\n\nCode block.\n\nA table.");
        assert_eq!(prose("<orchestrator_status>{\"state\""), "");
    }

    #[test]
    fn paths_and_addresses_are_said_short() {
        assert_eq!(spoken("in src/voice/mod.rs:12:4, then"), "in mod.rs, then");
        assert_eq!(spoken("(C:\\work\\notes.md)"), "(notes.md)");
        assert_eq!(spoken("lib.rs:7."), "lib.rs.");
        assert_eq!(spoken("under crates/drift-gpui/src"), "under src");
        assert_eq!(spoken("read and/or write at 10:30"), "read and/or write at 10:30");
        assert_eq!(spoken("https://docs.rs/tokio?x=1 has it"), "docs.rs has it");
    }

    #[test]
    fn long_text_is_cut_where_a_reader_would_pause() {
        assert_eq!(pieces("one\n\ntwo\n\nthree", 8), ["one\n\ntwo", "three"]);
        assert_eq!(
            pieces("One two. Three four. Five", 21),
            ["One two. Three four.", "Five"]
        );
        assert_eq!(pieces("aaa bbb ccc", 8), ["aaa bbb", "ccc"]);
        assert_eq!(pieces("ééé", 3), ["é", "é", "é"]);
        assert!(pieces("", 10).is_empty());
    }
}
