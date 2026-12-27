//! What an open tool row shows under its header: a command's output, a change's diff, a read's lines, or for any
//! other tool what it was given and what it returned.

use drift_types::session::PartRow;
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};
use serde_json::Value;

use super::{Scene, picture};
use crate::design::{color, corner_px, px, text_px, type_};
use crate::diff;
use crate::i18n::t;
use crate::search::selectable;
use crate::tools::{Call, capitalized};
use crate::wheel::{inner, nested};

/// Output beyond this is cut before it is drawn; long outputs otherwise stall the view.
const MAX_INLINE: usize = 4000;
/// A tool's own result is what the card is opened for, so it keeps far more; the engine caps it near 20 KB.
const MAX_RETURNED: usize = 20_000;
/// Words of a field's name written in capitals.
const ACRONYMS: [&str; 9] = ["id", "url", "uri", "api", "pr", "html", "json", "sql", "ui"];

pub fn render(scene: &Scene, row: &PartRow, call: &Call) -> Option<AnyElement> {
    let failed = call.failed();
    let shown = match call.name {
        "task" | "spawn_thread" => task(scene, row, call),
        "bash" => Some(super::shell::body(scene, row, call)),
        "exec" | "wait" => script(scene, row, call),
        "apply_patch" if call.file_changes().len() > 1 => Some(patch(row, call)),
        "read" if !failed => {
            read_picture(scene, call).or_else(|| (!call.output().is_empty()).then(|| read(scene, row, call)))
        }
        _ => change(row, call).or_else(|| generic(scene, row, call)),
    };
    // A command's failure is its output; any other tool's is said in a card of its own.
    let error = (failed && call.name != "bash").then(|| {
        let said = match call.output() {
            "" => t("drift.tool.failed").to_string(),
            output => clip(&clean(output), MAX_INLINE),
        };
        card()
            .bg(color::danger().opacity(0.08))
            .text_size(text_px(13.))
            .text_color(color::ink_muted())
            .child(selectable(SharedString::from(format!("failed-{}", row.id)), said))
    });
    if shown.is_none() && error.is_none() {
        return None;
    }

    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .children(shown)
            .children(error)
            .into_any_element(),
    )
}

fn card() -> Div {
    div()
        .min_w_0()
        .rounded(corner_px(8.))
        .bg(color::raised().opacity(0.45))
        .px(px(12.))
        .py(px(10.))
}

/// Text in the code face in a box that scrolls past `max_height`.
fn code(scene: &Scene, id: String, text: &str, max_height: f32) -> AnyElement {
    let look = type_::code();
    let scroll = scene.transcript.scroll(&id);
    let shown = div()
        .id(SharedString::from(id))
        .max_h(px(max_height))
        .overflow_y_scroll()
        .font_family(type_::code_font())
        .text_size(px(look.size()))
        .line_height(px((look.size() * 1.5).round()))
        .child(selectable("words", look.untab(text)));
    inner(shown, &scroll).into_any_element()
}

/// `text` without terminal colour codes, and with carriage returns as line breaks.
pub(crate) fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\u{1b}' if chars.peek() == Some(&'[') => {
                chars.next();
                // A control sequence runs to its final byte, in `@` to `~`.
                for code in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&code) {
                        break;
                    }
                }
            }
            '\u{1b}' => {}
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}\n...", &text[..cut]),
        None => text.to_string(),
    }
}

/// The file a call read or changed.
fn path_of<'a>(call: &Call<'a>) -> &'a str {
    call.file_changes()
        .first()
        .map_or_else(|| call.text("filePath"), |file| file.file_path.as_str())
}

/// Its path, above what the call shows.
fn path_line(call: &Call) -> Option<AnyElement> {
    let path = path_of(call);
    (!path.is_empty()).then(|| {
        div()
            .px(px(4.))
            .mb(px(4.))
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(path.to_string())
            .into_any_element()
    })
}

/// Each file a patch changed, by name, with its change.
fn patch(row: &PartRow, call: &Call) -> AnyElement {
    let files = call.file_changes().iter().enumerate().map(|(index, file)| {
        let name = match file.relative_path.as_str() {
            "" => &file.file_path,
            relative => relative,
        };
        div()
            .child(
                div()
                    .px(px(4.))
                    .mb(px(4.))
                    .font_family(type_::code_font())
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(name.to_string()),
            )
            .child(diff::unified(
                SharedString::from(format!("patch-{}-{index}", row.id)),
                &file.file_path,
                &file.patch,
                320.,
            ))
    });
    div().flex().flex_col().gap(px(8.)).children(files).into_any_element()
}

/// What a read returned, as the model saw it.
fn read(scene: &Scene, row: &PartRow, call: &Call) -> AnyElement {
    let lines = code(
        scene,
        format!("read-{}", row.id),
        &clip(call.output(), MAX_RETURNED),
        320.,
    );
    div()
        .children(path_line(call))
        .child(card().text_color(color::ink_muted()).child(lines))
        .into_any_element()
}

/// A picture a read showed the model, under the path it came from.
fn read_picture(scene: &Scene, call: &Call) -> Option<AnyElement> {
    let hash = *picture::hashes(call).first()?;
    Some(
        div()
            .children(path_line(call))
            .children(picture::view(scene, hash))
            .into_any_element(),
    )
}

/// The change an edit made, or the file a write is still streaming, drawn as the diff it will be.
fn change(row: &PartRow, call: &Call) -> Option<AnyElement> {
    let written = || {
        let content = call.text("content");
        (call.name == "write" && !content.is_empty()).then(|| added(content))
    };
    let patch = call.diff().map(str::to_string).or_else(written)?;
    let path = path_of(call);
    Some(
        div()
            .children(path_line(call))
            .child(diff::unified(
                SharedString::from(format!("diff-{}", row.id)),
                path,
                &patch,
                320.,
            ))
            .into_any_element(),
    )
}

/// A new file's content as a unified diff that adds every line.
fn added(content: &str) -> String {
    let lines: Vec<&str> = content.strip_suffix('\n').unwrap_or(content).split('\n').collect();
    let mut diff = format!("@@ -0,0 +1,{} @@", lines.len());
    for line in lines {
        diff.push_str("\n+");
        diff.push_str(line);
    }
    diff
}

/// A delegated job: what the subagent was asked, and its own words back.
fn task(scene: &Scene, row: &PartRow, call: &Call) -> Option<AnyElement> {
    let prompt = match call.text("prompt") {
        "" => call.text("task"),
        prompt => prompt,
    };
    let output = match call.active() {
        true => "",
        false => call.output(),
    };
    let result = output
        .split_once("<task_result>")
        .and_then(|(_, rest)| rest.split_once("</task_result>"))
        .map_or(output, |(result, _)| result)
        .trim();
    // The engine tells the model how to continue the subagent; the card shows the subagent's own words.
    let result = match result.rfind("\n\n(task_id: ") {
        Some(cut) if result.ends_with(')') => &result[..cut],
        _ => result,
    };
    if prompt.is_empty() && result.is_empty() {
        return None;
    }

    let asked = (!prompt.is_empty()).then(|| {
        let key = format!("asked-{}", row.id);
        let scroll = scene.transcript.scroll(&key);
        inner(
            div()
                .id(SharedString::from(key))
                .max_h(px(160.))
                .overflow_y_scroll()
                .text_size(text_px(13.))
                .text_color(color::ink_faint())
                .child(clip(prompt, MAX_INLINE)),
            &scroll,
        )
    });
    let place = scene.transcript.place();
    let answered = (!result.is_empty()).then(|| {
        let key = format!("answered-{}", row.id);
        let scroll = scene.transcript.scroll(&key);
        inner(
            div()
                .id(SharedString::from(key))
                .max_h(px(320.))
                .overflow_y_scroll()
                .text_size(text_px(14.))
                .text_color(color::ink_muted())
                .child(
                    TextView::markdown(
                        SharedString::from(format!("result-{}", row.id)),
                        crate::prose::written(result),
                    )
                    .style(scene.transcript.style.clone())
                    .image_source(move |address| place.source(address))
                    .selectable(true),
                ),
            &scroll,
        )
    });
    Some(
        card()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(asked)
            .children(answered)
            .into_any_element(),
    )
}

/// A script the model ran its tools from, then what it has put out so far or in the end.
fn script(scene: &Scene, row: &PartRow, call: &Call) -> Option<AnyElement> {
    let source = Some(call.script()).filter(|source| !source.trim().is_empty());
    let output = Some(clean(call.output())).filter(|output| !output.trim().is_empty() && !call.failed());
    let pictures = picture::gallery(scene, &picture::returned(call));
    if source.is_none() && output.is_none() && pictures.is_none() {
        return None;
    }

    let source = source.map(|source| {
        let key = format!("script-{}", row.id);
        let scroll = scene.transcript.scroll(&key);
        inner(
            div()
                .id(SharedString::from(key))
                .max_h(px(320.))
                .overflow_y_scroll()
                .child(
                    TextView::markdown(
                        SharedString::from(format!("source-{}", row.id)),
                        format!("````js\n{source}\n````"),
                    )
                    .style(scene.transcript.style.clone())
                    .selectable(true),
                ),
            &scroll,
        )
    });
    let output = output.map(|output| {
        let text = clip(&output, MAX_RETURNED);
        div()
            .text_color(color::ink_muted())
            .child(code(scene, format!("put-out-{}", row.id), &text, 320.))
    });

    Some(
        card()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(source)
            .children(output)
            .children(pictures)
            .into_any_element(),
    )
}

/// A field's name as words: `case_number` and `caseNumber` both read "Case number", `work_item_id` "Work item ID".
fn field_label(key: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut before: Option<char> = None;
    for character in key.chars() {
        let breaks = matches!(character, ' ' | '_' | '-');
        let humps =
            character.is_uppercase() && before.is_some_and(|before| before.is_lowercase() || before.is_ascii_digit());
        if (breaks || humps) && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if !breaks {
            word.push(character);
        }
        before = Some(character);
    }
    words.extend(Some(word).filter(|word| !word.is_empty()));
    let worded: Vec<String> = words
        .into_iter()
        .map(|word| match ACRONYMS.contains(&word.to_lowercase().as_str()) {
            true => word.to_uppercase(),
            false => word.to_lowercase(),
        })
        .collect();
    capitalized(&worded.join(" "))
}

/// A value as a row shows it, and whether it kept its JSON shape.
fn field_text(value: &Value) -> Option<(String, bool)> {
    let flat = |items: &[Value]| items.iter().all(|item| !item.is_object() && !item.is_array());
    let text = match value {
        Value::Null => return None,
        Value::String(text) => (text.clone(), false),
        Value::Array(items) if flat(items) => {
            let listed: Vec<String> = items
                .iter()
                .map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_string))
                .collect();
            (listed.join(", "), false)
        }
        Value::Array(_) | Value::Object(_) => (serde_json::to_string_pretty(value).unwrap_or_default(), true),
        other => (other.to_string(), false),
    };
    (!text.0.is_empty()).then_some(text)
}

/// Text written to be read as Markdown: headings, lists, fences, quotes, tables, bold runs and links.
fn reads_as_markdown(text: &str) -> bool {
    let opens = |line: &str| {
        let line = line.trim_start();
        let numbered = line
            .split_once(". ")
            .is_some_and(|(number, _)| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()));
        line.starts_with("# ")
            || line.starts_with("## ")
            || line.starts_with("### ")
            || ["- ", "* ", "+ ", "```", "> ", "|"]
                .iter()
                .any(|sign| line.starts_with(sign))
            || numbered
    };
    text.lines().any(opens) || text.contains("**") || (text.contains("](") && text.contains('['))
}

/// Any other tool: what it was given, field by field, and what it returned.
fn generic(scene: &Scene, row: &PartRow, call: &Call) -> Option<AnyElement> {
    let fields: Vec<(String, String, bool)> = call
        .input
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let (text, structured) = field_text(value)?;
            Some((field_label(key), text, structured))
        })
        .collect();
    let returned = clean(call.output()).trim().to_string();
    let returned = Some(returned).filter(|text| !text.is_empty() && !call.failed());
    let pictures = picture::returned(call);
    if fields.is_empty() && returned.is_none() && pictures.is_empty() {
        return None;
    }

    let heading = |key: &'static str| {
        div()
            .mb(px(4.))
            .text_size(text_px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::ink_faint())
            .child(t(key))
    };
    let given = (!fields.is_empty()).then(|| {
        let rows = fields
            .into_iter()
            .enumerate()
            .map(|(index, (label, text, structured))| {
                div()
                    .flex()
                    .gap(px(24.))
                    .child(
                        div()
                            .w(px(112.))
                            .flex_shrink_0()
                            .text_color(color::ink_faint())
                            .child(label),
                    )
                    .child(nested(
                        div()
                            .id(SharedString::from(format!("field-{}-{index}", row.id)))
                            .flex_1()
                            .min_w_0()
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .text_color(color::ink_muted())
                            .when(structured, |value| {
                                value.font_family(type_::code_font()).text_size(text_px(12.))
                            })
                            .child(selectable("value", clip(&text, MAX_INLINE))),
                    ))
            });
        div()
            .child(heading("drift.tool.input"))
            .child(div().flex().flex_col().gap(px(4.)).children(rows))
    });
    let has_input = given.is_some();
    let shown = returned.map(|text| {
        let pretty = serde_json::from_str::<Value>(&text)
            .ok()
            .filter(|value| value.is_object() || value.is_array())
            .and_then(|value| serde_json::to_string_pretty(&value).ok());
        let shown = match (pretty, reads_as_markdown(&text)) {
            (Some(json), _) => code(scene, format!("out-{}", row.id), &clip(&json, MAX_RETURNED), 320.),
            (None, false) => code(scene, format!("out-{}", row.id), &clip(&text, MAX_RETURNED), 320.),
            (None, true) => nested(
                div()
                    .id(SharedString::from(format!("out-{}", row.id)))
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(
                        TextView::markdown(
                            SharedString::from(format!("out-md-{}", row.id)),
                            crate::prose::written(&clip(&text, MAX_RETURNED)),
                        )
                        .style(scene.transcript.style.clone())
                        .selectable(true),
                    ),
            )
            .into_any_element(),
        };
        div().text_color(color::ink_muted()).child(shown)
    });
    let gallery = picture::gallery(scene, &pictures);
    let result = (shown.is_some() || gallery.is_some()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(has_input, |section| {
                section.border_t_1().border_color(color::edge()).pt(px(10.))
            })
            .child(heading("drift.tool.output"))
            .children(shown)
            .children(gallery)
    });

    Some(
        card()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(text_px(13.))
            .children(given)
            .children(result)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{added, clean, field_label};

    #[test]
    fn field_names_read_as_words() {
        assert_eq!(field_label("case_number"), "Case number");
        assert_eq!(field_label("caseNumber"), "Case number");
        assert_eq!(field_label("work_item_id"), "Work item ID");
    }

    #[test]
    fn terminal_colours_and_carriage_returns_are_cleaned() {
        assert_eq!(clean("\u{1b}[31mred\u{1b}[0m\r\nnext\rover"), "red\nnext\nover");
    }

    #[test]
    fn a_new_file_is_a_diff_that_adds_every_line() {
        assert_eq!(added("a\nb\n"), "@@ -0,0 +1,2 @@\n+a\n+b");
    }
}
