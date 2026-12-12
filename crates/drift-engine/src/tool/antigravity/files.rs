//! `read_file`, `write_file` and `edit_file` with Antigravity's limits, refusals and words.

use serde_json::{Value, json};

use super::saying;
use crate::tool::encoding::decode;
use crate::tool::{Context, Output, Tool, ToolError};

/// Each read returns at most this many lines, and of those at most this many bytes, as Antigravity's do.
const MAX_LINES: usize = 800;
const MAX_BYTES: usize = 46_080;

/// Text files are read here as Antigravity reads them; anything else (an image, a PDF) as Drift's `read` reads it.
pub(super) async fn read(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let path = ctx.resolve(args["Path"].as_str().unwrap_or_default());
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ToolError("file does not exist".into()));
        }
        Err(error) => return Err(ToolError(error.to_string())),
    };
    let Some((text, _)) = decode(&bytes) else {
        return tool.run(ctx, input.clone()).await;
    };
    ctx.files.mark_read(&path);

    let name = path.to_string_lossy().into_owned();
    Ok(Output::new(name, shown(&text, args)))
}

/// The lines asked for, numbered, under Antigravity's header.
fn shown(text: &str, args: &Value) -> String {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let ends_open = !body.is_empty() && !body.ends_with('\n');
    let lines: Vec<&str> = body.lines().collect();
    let total = lines.len();
    let number = |key: &str| args[key].as_u64().map(|value| value as usize);
    let first = number("StartLine").unwrap_or(1).max(1);
    let asked_last = number("EndLine").unwrap_or(total).min(total);
    let last = asked_last.min(first + MAX_LINES - 1);
    if first > total.max(1) || first > asked_last.max(first) {
        return format!("Showing lines {first}-{first} of {total}\n");
    }

    let numbered: Vec<String> = (first..=last)
        .map(|line| format!("{line}: {}", lines.get(line - 1).copied().unwrap_or_default()))
        .collect();
    let range = numbered.join("\n");
    let offset = number("ByteOffset").unwrap_or(0).min(range.len());
    let rest = &range[floor(&range, offset)..];
    if rest.len() > MAX_BYTES {
        let end = floor(&range, offset + MAX_BYTES);
        return format!(
            "Partial read (lines {first}-{last} of {total}). Showing bytes {offset}-{end} of {} in this line range, truncated at the {MAX_BYTES}-byte limit. To read the rest of this line range, call this tool again with the same StartLine and EndLine and ByteOffset={end}.\n{}",
            range.len(),
            &range[floor(&range, offset)..end],
        );
    }
    let mut out = if last < asked_last {
        format!(
            "Partial read (lines {first}-{last} of {total}). To read further, call this tool again with StartLine={}.\n{rest}",
            last + 1
        )
    } else {
        format!("Showing lines {first}-{last} of {total}\n{rest}")
    };
    if ends_open && last == total {
        out.push_str("\n(no newline at end of file)");
    }

    out
}

/// The nearest character boundary at or before `at`.
fn floor(text: &str, at: usize) -> usize {
    (0..=at.min(text.len()))
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0)
}

/// A new file, or with `Overwrite` a replaced one, or with `Append` more at the end; an existing file is otherwise
/// refused, as Antigravity refuses it.
pub(super) async fn write(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let shown_path = args["Path"].as_str().unwrap_or_default();
    let path = ctx.resolve(shown_path);
    let content = args["Content"].as_str().unwrap_or_default();
    let existing = tokio::fs::read(&path).await.ok();
    let flag = |key: &str| args[key].as_bool() == Some(true);
    let content = match (existing, flag("Overwrite"), flag("Append")) {
        (Some(_), true, true) => return Err(ToolError("Append cannot be combined with Overwrite=true".into())),
        (Some(before), _, true) => {
            let before = decode(&before).map(|(text, _)| text).unwrap_or_default();
            let joint = if before.is_empty() || before.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            format!("{before}{joint}{content}")
        }
        (Some(_), false, false) => {
            return Err(ToolError(format!(
                "{shown_path} already exists. To overwrite it, retry with Overwrite=true. To edit it, view its contents first and use a code edit tool. Otherwise, choose a different file name"
            )));
        }
        _ => content.to_string(),
    };
    // Overwrite and Append need no read first in Antigravity.
    ctx.files.mark_read(&path);
    let mut drift = input.clone();
    drift["content"] = json!(content);

    tool.run(ctx, drift).await.map(|done| saying(done, "Created file."))
}

/// Every edit's Target replaced wherever it appears, all of them or none, reported in Antigravity's words.
pub(super) async fn edit(tool: &dyn Tool, ctx: &Context, input: &Value, args: &Value) -> Result<Output, ToolError> {
    let shown_path = args["Path"].as_str().unwrap_or_default();
    let path = ctx.resolve(shown_path);
    let several = args["Edits"].as_array().filter(|edits| !edits.is_empty());
    let edits: Vec<(&str, &str)> = match several {
        Some(edits) => edits.iter().map(pair).collect(),
        None => vec![pair(args)],
    };
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| ToolError("file does not exist".into()))?;
    let text = decode(&bytes).map(|(text, _)| text).unwrap_or_default();
    refuse_misses(&text, &edits, several.is_some())?;

    let mut drift = input.clone();
    drift["edits"] = edits
        .iter()
        .map(|(old, new)| json!({ "old_string": old, "new_string": new, "replace_all": true }))
        .collect();
    let done = tool.run(ctx, drift).await?;
    let replacements = done.metadata.replacements.unwrap_or_default();
    let (added, removed) = done
        .metadata
        .file_changes
        .as_deref()
        .and_then(<[_]>::first)
        .map_or((0, 0), |change| (change.additions, change.deletions));
    let text_out = if several.is_some() {
        format!(
            "Applied {} edits ({replacements} replacements) in {shown_path} (+{added}/-{removed} lines).",
            edits.len()
        )
    } else {
        let line = text
            .find(edits[0].0)
            .map_or(1, |at| text[..at].matches('\n').count() + 1);
        let plural = if replacements == 1 { "" } else { "s" };
        format!(
            "Made {replacements} replacement{plural} in {shown_path} starting at line {line} (+{added}/-{removed} lines)."
        )
    };

    Ok(saying(done, text_out))
}

fn pair(edit: &Value) -> (&str, &str) {
    (
        edit["Target"].as_str().unwrap_or_default(),
        edit["Replacement"].as_str().unwrap_or_default(),
    )
}

/// Antigravity's edits match exactly; a Target not in the file stops them all.
fn refuse_misses(text: &str, edits: &[(&str, &str)], several: bool) -> Result<(), ToolError> {
    const MISS: &str =
        "target content not found in the file; the Target must exactly match existing file text, including whitespace";
    let misses: Vec<String> = edits
        .iter()
        .enumerate()
        .filter(|(_, (target, _))| target.is_empty() || !text.contains(target))
        .map(|(index, _)| format!("- edit {}: {MISS}", index + 1))
        .collect();

    match (misses.is_empty(), several) {
        (true, _) => Ok(()),
        (false, true) => Err(ToolError(format!(
            "no edits were applied; fix these and send all the edits again:\n{}",
            misses.join("\n")
        ))),
        (false, false) => Err(ToolError(MISS.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_file_reads_with_antigravity_s_header_and_notes_a_missing_last_newline() {
        let shown = shown("ALPHA\nbeta\ngamma", &json!({}));
        assert_eq!(
            shown,
            "Showing lines 1-3 of 3\n1: ALPHA\n2: beta\n3: gamma\n(no newline at end of file)"
        );
        let ranged = shown_range();
        assert_eq!(ranged, "Showing lines 2-3 of 4\n2: b\n3: c");
    }

    fn shown_range() -> String {
        shown("a\nb\nc\nd\n", &json!({ "StartLine": 2, "EndLine": 3 }))
    }

    #[test]
    fn a_long_read_stops_at_800_lines_and_46080_bytes_as_antigravity_s_did() {
        let text = (1..=1200).fold(String::new(), |text, line| {
            text + &format!(
                "line {line} {}
",
                "x".repeat(60)
            )
        });

        let shown = shown(&text, &json!({}));
        let (head, body) = shown.split_once('\n').unwrap();
        assert_eq!(
            head,
            "Partial read (lines 1-800 of 1200). Showing bytes 0-46080 of 59783 in this line range, truncated at the 46080-byte limit. To read the rest of this line range, call this tool again with the same StartLine and EndLine and ByteOffset=46080."
        );
        assert_eq!(body.len(), 46_080);
        assert!(body.ends_with("618: line 618 xxxxxxx"), "{}", &body[body.len() - 40..]);
    }

    #[test]
    fn a_missing_target_names_every_edit_that_missed() {
        let refused = refuse_misses("red green", &[("red", "blue"), ("absent", "x")], true)
            .unwrap_err()
            .0;
        assert_eq!(
            refused,
            "no edits were applied; fix these and send all the edits again:\n- edit 2: target content not found in the file; the Target must exactly match existing file text, including whitespace"
        );
    }
}
