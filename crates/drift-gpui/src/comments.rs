//! Comments on lines of the review panel's diffs: written under the line, shown as chips over the composer, and
//! sent with the next prompt as one text attachment the model reads.

use std::collections::HashMap;
use std::rc::Rc;

use base64::Engine as _;
use drift_types::session::Part;
use drift_types::session::review::ReviewFile;
use gpui_kit::component::diff::{DiffAnnotation, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::input::{Escape, InputEvent, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, AppContext as _, Autocapitalize, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px, type_};
use crate::i18n::{t, t_with};
use crate::review::same_path;

/// Which version of the file a commented line belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Added,
    Removed,
    Unchanged,
}

#[derive(Clone)]
pub struct Comment {
    id: u64,
    path: String,
    /// The line's number on its side of the change.
    line: usize,
    side: Side,
    code: String,
    text: String,
}

/// A comment being written under a line, or one being edited.
pub struct Writing {
    position: DiffLinePosition,
    editing: Option<u64>,
    input: Entity<TextareaState>,
    _typing: Subscription,
}

impl Comment {
    fn position(&self) -> DiffLinePosition {
        let side = match self.side {
            Side::Removed => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        DiffLinePosition::new(self.path.clone(), side, self.line)
    }
}

fn line_label(side: Side, line: usize) -> String {
    let key = match side {
        Side::Removed => "drift.review.comment.removedLine",
        _ => "drift.review.comment.line",
    };
    t_with(key, &[("line", &line.to_string())])
}

/// The merged line at `line` of `side`, with whether it was added, removed or kept.
pub fn line_at(file: &ReviewFile, side: DiffSide, line: usize) -> Option<(Side, String)> {
    let skipped = match side {
        DiffSide::Modified => '-',
        DiffSide::Original => '+',
    };
    let merged = file
        .lines
        .iter()
        .filter(|merged| !merged.starts_with(skipped))
        .nth(line.checked_sub(1)?)?;
    let kind = match merged.chars().next() {
        Some('+') => Side::Added,
        Some('-') => Side::Removed,
        _ => Side::Unchanged,
    };
    Some((kind, merged.get(1..).unwrap_or_default().to_string()))
}

/// The comments as the model reads them: each file and line, the line itself, then what the user wrote.
fn comments_text(comments: &[Comment]) -> String {
    let notes = comments.iter().map(|comment| {
        let side = match comment.side {
            Side::Added => "added",
            Side::Removed => "removed",
            Side::Unchanged => "unchanged",
        };
        format!(
            "{} line {} ({side}):\n    {}\n{}",
            comment.path, comment.line, comment.code, comment.text
        )
    });
    std::iter::once("Comments on specific lines of the code, from the review panel:".to_string())
        .chain(notes)
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl Shell {
    /// `--stage comment`: in an open review, a comment saved on the first added line and one being written on the next.
    #[cfg(feature = "snapshot")]
    pub fn stage_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Some(Ok(review))) = self.review.as_ref().map(|panel| panel.loaded.as_ref()) else {
            return;
        };
        let Some((path, line)) = review.files.iter().find_map(|file| {
            let at = (1..).zip(file.lines.iter().filter(|line| !line.starts_with('-')));
            let line = at.into_iter().find(|(_, merged)| merged.starts_with('+'))?.0;
            Some((file.path.clone(), line))
        }) else {
            return;
        };
        let position = |line| DiffLinePosition::new(path.clone(), DiffSide::Modified, line);
        self.write_comment(position(line), None, window, cx);
        if let Some(writing) = self.review.as_ref().and_then(|panel| panel.writing.as_ref()) {
            let input = writing.input.clone();
            input.update(cx, |input, cx| {
                input.set_value("Gate this behind the probe flag.", window, cx)
            });
        }
        self.save_comment(cx);
        self.write_comment(position(line + 1), None, window, cx);
    }

    /// Opens a note under the last line of `range`, or under the line it names.
    pub fn start_comment(&mut self, range: &DiffLineRange, window: &mut Window, cx: &mut Context<Self>) {
        let position = DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
        self.write_comment(position, None, window, cx);
    }

    /// Opens the editor under `position`, holding the comment `editing` when one is being changed.
    fn write_comment(
        &mut self,
        position: DiffLinePosition,
        editing: Option<(u64, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (editing, text) = editing.map_or((None, String::new()), |(id, text)| (Some(id), text));
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder(t("drift.review.comment.placeholder"))
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
        });
        input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
        });
        let typing = cx.subscribe_in(&input, window, |shell, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                shell.save_comment(cx);
            }
        });
        if let Some(panel) = self.review.as_mut() {
            panel.writing = Some(Writing {
                position,
                editing,
                input,
                _typing: typing,
            });
        }
        cx.notify();
    }

    fn save_comment(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.review.as_mut() else {
            return;
        };
        let Some(writing) = panel.writing.take() else {
            return;
        };
        let text = writing.input.read(cx).value().trim().to_string();
        let file = match &panel.loaded {
            Some(Ok(review)) => review
                .files
                .iter()
                .find(|file| same_path(&file.path, writing.position.path())),
            _ => None,
        };
        let found = file.and_then(|file| line_at(file, writing.position.side(), writing.position.line()));
        if let (false, Some((side, code))) = (text.is_empty(), found) {
            let id = writing.editing.unwrap_or_else(|| {
                self.next_comment += 1;
                self.next_comment
            });
            let comment = Comment {
                id,
                path: writing.position.path().to_string(),
                line: writing.position.line(),
                side,
                code,
                text,
            };
            match self.comments.iter_mut().find(|known| known.id == id) {
                Some(known) => *known = comment,
                None => self.comments.push(comment),
            }
        }
        cx.notify();
    }

    fn cancel_comment(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.review.as_mut() {
            panel.writing = None;
        }
        cx.notify();
    }

    fn edit_comment(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(comment) = self.comments.iter().find(|comment| comment.id == id).cloned() {
            self.write_comment(comment.position(), Some((id, comment.text)), window, cx);
        }
    }

    fn remove_comment(&mut self, id: u64, cx: &mut Context<Self>) {
        self.comments.retain(|comment| comment.id != id);
        cx.notify();
    }

    /// The comments as one text file for the prompt being sent, which takes them.
    pub fn comment_part(comments: &[Comment]) -> Option<Part> {
        if comments.is_empty() {
            return None;
        }
        let text = comments_text(comments);
        let url = format!(
            "data:text/plain;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(text)
        );
        Some(Part::File {
            mime: "text/plain".into(),
            name: "review-comments.md".into(),
            url,
            path: None,
            image: None,
            media: None,
        })
    }

    /// The saved comments on this review's files, and the note being written, as annotations with their notes.
    pub fn comment_annotations(&self, files: &[ReviewFile]) -> (Vec<DiffAnnotation>, CommentNotes) {
        let mut notes = HashMap::new();
        let mut annotations = Vec::new();
        let writing = self.review.as_ref().and_then(|panel| panel.writing.as_ref());
        for comment in &self.comments {
            let in_review = files.iter().any(|file| file.path == comment.path);
            if !in_review || writing.is_some_and(|writing| writing.editing == Some(comment.id)) {
                continue;
            }
            let name = format!("comment-{}", comment.id);
            annotations.push(DiffAnnotation::line(
                SharedString::from(name.clone()),
                comment.position(),
            ));
            notes.insert(name, Note::Saved(comment.clone()));
        }
        if let Some(writing) = writing {
            let side = match writing.position.side() {
                DiffSide::Original => Side::Removed,
                DiffSide::Modified => Side::Added,
            };
            let label = line_label(side, writing.position.line());
            annotations.push(DiffAnnotation::line("comment-writing", writing.position.clone()));
            notes.insert("comment-writing".into(), Note::Writing(writing.input.clone(), label));
        }
        (annotations, Rc::new(notes))
    }
}

pub enum Note {
    Saved(Comment),
    Writing(Entity<TextareaState>, String),
}

pub type CommentNotes = Rc<HashMap<String, Note>>;

fn note_box(child: impl IntoElement) -> AnyElement {
    div()
        .px(px(16.))
        .py(px(6.))
        .font_family(type_::ui_font())
        .child(child)
        .into_any_element()
}

fn icon_button(id: String, icon: &'static str, hint: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    let button = div()
        .id(SharedString::from(id))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()));
    control::hinted(button, t(hint))
}

/// A comment's note for its annotation: the editor while one is written, else the saved comment with Edit and
/// Delete; none for an annotation that is not a comment's.
pub fn note(notes: &CommentNotes, id: &ElementId, shell: &WeakEntity<Shell>) -> Option<AnyElement> {
    let ElementId::Name(name) = id else {
        return None;
    };
    Some(match notes.get(name.as_ref())? {
        Note::Writing(input, label) => {
            let (saving, cancelling) = (shell.clone(), shell.clone());
            let editor = div()
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::accent().opacity(0.7))
                .bg(color::surface())
                .px(px(12.))
                .py(px(8.))
                .capture_action(move |_: &Escape, _, cx| {
                    cancelling.update(cx, |shell, cx| shell.cancel_comment(cx)).ok();
                })
                .child(
                    div()
                        .text_size(text_px(11.))
                        .text_color(color::ink_faint())
                        .child(label.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .mt(px(4.))
                                .text_size(text_px(13.))
                                .child(Textarea::new(input).appearance(false)),
                        )
                        .child(
                            icon_button("comment-save".into(), "icons/arrow-up.svg", "drift.review.comment.save")
                                .on_click(move |_, _, cx| {
                                    saving.update(cx, |shell, cx| shell.save_comment(cx)).ok();
                                }),
                        ),
                );
            note_box(editor)
        }
        Note::Saved(comment) => {
            let (editing, removing, id) = (shell.clone(), shell.clone(), comment.id);
            let saved = div()
                .flex()
                .items_start()
                .gap(px(8.))
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::edge())
                .bg(color::surface())
                .px(px(12.))
                .py(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(text_px(11.))
                                .text_color(color::ink_faint())
                                .child(line_label(comment.side, comment.line)),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(text_px(13.))
                                .text_color(color::ink())
                                .child(comment.text.clone()),
                        ),
                )
                .child(
                    icon_button(
                        format!("comment-edit-{id}"),
                        "icons/square-pen.svg",
                        "drift.review.comment.edit",
                    )
                    .on_click(move |_, window, cx| {
                        editing.update(cx, |shell, cx| shell.edit_comment(id, window, cx)).ok();
                    }),
                )
                .child(
                    icon_button(
                        format!("comment-remove-{id}"),
                        "icons/trash.svg",
                        "drift.review.comment.remove",
                    )
                    .on_click(move |_, _, cx| {
                        removing.update(cx, |shell, cx| shell.remove_comment(id, cx)).ok();
                    }),
                );
            note_box(saved)
        }
    })
}

/// The comments over the composer, each with the file and line it is on and a way to take it out.
pub fn chips(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    shell
        .comments
        .iter()
        .map(|comment| {
            let id = comment.id;
            let name = comment.path.rsplit('/').next().unwrap_or(&comment.path);
            let remove = icon_button(
                format!("comment-unstage-{id}"),
                "icons/x.svg",
                "drift.review.comment.remove",
            )
            .on_click(cx.listener(move |shell, _, _, cx| shell.remove_comment(id, cx)));
            let chip = div()
                .id(SharedString::from(format!("comment-chip-{id}")))
                .flex()
                .items_center()
                .gap(px(8.))
                .max_w(px(256.))
                .rounded(corner_px(6.))
                .border_1()
                .border_color(color::edge())
                .bg(color::raised())
                .pl(px(6.))
                .pr(px(4.))
                .py(px(4.))
                .text_size(text_px(12.))
                .text_color(color::ink_muted())
                .child(
                    div()
                        .flex_shrink_0()
                        .rounded(corner_px(4.))
                        .bg(color::overlay())
                        .px(px(4.))
                        .font_family(type_::code_font())
                        .text_size(text_px(10.))
                        .text_color(color::accent())
                        .child(t("drift.review.comment.chip").to_uppercase()),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(div().truncate().child(comment.text.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(text_px(11.))
                                .text_color(color::ink_faint())
                                .child(format!("{name}:{}", comment.line)),
                        ),
                )
                .child(remove);
            control::hinted(chip, format!("{}:{}\n\n{}", comment.path, comment.line, comment.text)).into_any_element()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use drift_types::session::review::{FileStatus, Preview, ReviewFile};
    use gpui_kit::component::diff::DiffSide;

    use super::{Side, line_at};

    #[test]
    fn a_line_is_found_by_its_number_on_its_side() {
        let file = ReviewFile {
            path: "a.rs".into(),
            location: None,
            status: FileStatus::Modified,
            additions: 1,
            deletions: 1,
            preview: Preview::Lines,
            lines: [" keep", "-old", "+new"].map(String::from).to_vec(),
        };
        assert_eq!(line_at(&file, DiffSide::Modified, 2), Some((Side::Added, "new".into())));
        assert_eq!(
            line_at(&file, DiffSide::Original, 2),
            Some((Side::Removed, "old".into()))
        );
        assert_eq!(
            line_at(&file, DiffSide::Modified, 1),
            Some((Side::Unchanged, "keep".into()))
        );
    }
}
