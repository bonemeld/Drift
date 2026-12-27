//! The review panel right of the chat: what a turn changed, or the workspace against git, or named files as they
//! are, each file a diff in one scrolling list, from the kit's `Diff`.

use std::collections::HashMap;
use std::rc::Rc;

use drift_types::session::review::{FileStatus, GitSource, Preview, Review, ReviewFile, ReviewRefs};
use gpui_kit::component::diff::{Diff, DiffAnnotation, DiffFile, DiffFileStatus, DiffHunkSeparator, DiffState};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
    prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{Cut as _, color, control, corner_px, icon_px, px, reach, text_px, type_};
use crate::i18n::{t, t_with};
use crate::picker::Item;

/// Files with more merged lines than this start folded.
const LARGE_FILE_LINES: usize = 4000;
/// Unchanged lines kept beside each change; longer runs fold.
const CONTEXT_LINES: usize = 3;
pub const WIDTH: f32 = 640.;
const NARROWEST: f32 = 360.;
const WIDEST: f32 = 1400.;

/// What the panel compares.
#[derive(Clone, PartialEq)]
pub enum Source {
    Turn {
        session: String,
        message: String,
    },
    Uncommitted,
    Branch(String),
    Commit(String),
    /// Workspace-relative paths, one a line, as they are on disk.
    Files(String),
}

pub struct ReviewPanel {
    pub source: Source,
    /// The turn the panel last showed, offered again among its sources.
    turn: Option<Source>,
    /// The file to scroll to once the review is in.
    focus: Option<String>,
    pub loaded: Option<Result<Review, String>>,
    pub diff: Entity<DiffState>,
    /// The review findings being walked through, when the panel was opened on them.
    pub walk: Option<crate::walk::Walk>,
    /// The walk moved, so the diff scrolls to its finding once the review is in.
    pub seek: bool,
    all_open: bool,
    refs: Option<ReviewRefs>,
    /// The comment being written under a line.
    pub writing: Option<crate::comments::Writing>,
}

/// The panel's left edge, being dragged.
pub struct ResizePanel;

impl Render for ResizePanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

pub fn saved_width(saved: Option<f32>) -> f32 {
    saved.map_or(WIDTH, |width| width.clamp(NARROWEST, WIDEST))
}

fn quoted(side: char, path: &str) -> String {
    format!("\"{side}/{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The file as a unified patch with one hunk over all its lines, which the kit folds around each change.
fn patch(file: &ReviewFile) -> String {
    let (a, b) = (quoted('a', &file.path), quoted('b', &file.path));
    let mut out = format!("diff --git {a} {b}\n");
    if file.preview == Preview::Binary {
        out.push_str(&format!("Binary files {a} and {b} differ\n"));
    }
    if file.preview != Preview::Lines || file.lines.is_empty() {
        return out;
    }
    let old = file.lines.iter().filter(|line| !line.starts_with('+')).count();
    let new = file.lines.iter().filter(|line| !line.starts_with('-')).count();
    let from = match file.status {
        FileStatus::Added => "/dev/null".to_string(),
        _ => a,
    };
    let to = match file.status {
        FileStatus::Deleted => "/dev/null".to_string(),
        _ => b,
    };
    let start = |count: usize| usize::from(count > 0);
    out.push_str(&format!(
        "--- {from}\n+++ {to}\n@@ -{},{old} +{},{new} @@\n",
        start(old),
        start(new)
    ));
    for line in &file.lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Every file the kit can draw; one whose patch it cannot read is left out rather than failing the rest.
fn diff_files(review: &Review) -> Vec<DiffFile> {
    review
        .files
        .iter()
        .filter_map(|file| DiffFile::parse(&patch(file)).ok())
        .flatten()
        .collect()
}

/// A review path names `focus` when it is the same file or its tail.
pub fn same_path(path: &str, focus: &str) -> bool {
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let (left, right) = (normalize(path), normalize(focus));
    left == right || right.ends_with(&format!("/{left}"))
}

fn preview_note(preview: Preview) -> Option<&'static str> {
    match preview {
        Preview::Lines => None,
        Preview::Binary => Some("drift.review.binary"),
        Preview::Large => Some("drift.review.large"),
        Preview::Unavailable => Some("drift.review.unavailable"),
    }
}

/// The branch "All changes" compares with: the repository's main line when it has one, else the first other branch.
pub fn default_base(refs: &ReviewRefs) -> Option<&str> {
    let preferred = [
        "main",
        "master",
        "origin/main",
        "origin/master",
        "develop",
        "origin/develop",
    ];
    preferred
        .into_iter()
        .find(|name| refs.branches.iter().any(|branch| branch == name))
        .or_else(|| refs.branches.first().map(String::as_str))
}

/// The sources the header offers: the turn, all changes since the main line, uncommitted ones, then every other
/// branch and the recent commits, each under its heading; and the one shown now.
fn source_items(panel: &ReviewPanel) -> (Vec<Item>, Option<String>) {
    let mut items = Vec::new();
    if panel.turn.is_some() {
        items.push(Item {
            id: "turn".into(),
            label: t("drift.review.source.turn").into(),
            ..Item::default()
        });
    }
    let refs = panel.refs.as_ref().filter(|refs| refs.repo);
    let base = refs.and_then(default_base);
    if let Some(base) = base {
        items.push(Item {
            id: format!("all:{base}"),
            label: t("drift.review.allChanges").into(),
            detail: Some(t_with("drift.review.versus", &[("base", base)])),
            ..Item::default()
        });
    }
    if refs.is_some() {
        items.push(Item {
            id: "uncommitted".into(),
            label: t("drift.review.source.uncommitted").into(),
            ..Item::default()
        });
    }
    let branches = refs.into_iter().flat_map(|refs| &refs.branches).map(|branch| Item {
        id: format!("branch:{branch}"),
        label: branch.clone(),
        group: Some(t("drift.review.compareAgainst").into()),
        ..Item::default()
    });
    let commits = refs.into_iter().flat_map(|refs| &refs.commits).map(|commit| Item {
        id: format!("commit:{}", commit.id),
        label: commit.subject.clone(),
        detail: Some(commit.short.clone()),
        group: Some(t("drift.review.commits").into()),
        ..Item::default()
    });
    items.extend(branches.chain(commits));
    let selected = match &panel.source {
        Source::Turn { .. } => Some("turn".to_string()),
        Source::Uncommitted => Some("uncommitted".into()),
        Source::Branch(branch) if Some(branch.as_str()) == base => Some(format!("all:{branch}")),
        Source::Branch(branch) => Some(format!("branch:{branch}")),
        Source::Commit(id) => Some(format!("commit:{id}")),
        Source::Files(_) => None,
    };
    (items, selected)
}

pub fn source_title(source: &Source, refs: Option<&ReviewRefs>) -> String {
    match source {
        Source::Turn { .. } => t("drift.review.source.turn").into(),
        Source::Uncommitted => t("drift.review.source.uncommitted").into(),
        Source::Files(_) => t("drift.review.source.files").into(),
        Source::Branch(base) => {
            let current = refs.and_then(|refs| refs.branch.as_deref()).unwrap_or("HEAD");
            format!("{base} \u{2192} {current}")
        }
        Source::Commit(id) => refs
            .and_then(|refs| refs.commits.iter().find(|commit| commit.id == *id))
            .map_or_else(
                || id.chars().take(7).collect(),
                |commit| format!("{} {}", commit.short, commit.subject),
            ),
    }
}

impl Shell {
    /// Opens the panel on `source`, scrolled to `focus` when given; the same source again reads it afresh.
    pub fn open_review(&mut self, source: Source, focus: Option<String>, cx: &mut Context<Self>) {
        let turn = match &source {
            Source::Turn { .. } => Some(source.clone()),
            _ => self.review.as_ref().and_then(|panel| panel.turn.clone()),
        };
        let diff = match self.review.take() {
            Some(panel) => panel.diff,
            None => cx.new(|cx| DiffState::new(Vec::new(), cx)),
        };
        let context = match source {
            Source::Files(_) => None,
            _ => Some(CONTEXT_LINES),
        };
        diff.update(cx, |diff, cx| diff.set_context_lines(context, cx));
        self.review = Some(ReviewPanel {
            source,
            turn,
            focus,
            loaded: None,
            diff,
            all_open: true,
            refs: None,
            walk: None,
            seek: false,
            writing: None,
        });
        self.share_review_sources(cx);
        self.load_review(cx);
        cx.notify();
    }

    /// A source picked in the header.
    pub fn pick_review_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let source = match id.split_once(':') {
            Some(("all" | "branch", branch)) => Source::Branch(branch.into()),
            Some(("commit", commit)) => Source::Commit(commit.into()),
            _ if id == "uncommitted" => Source::Uncommitted,
            _ => match self.review.as_ref().and_then(|panel| panel.turn.clone()) {
                Some(turn) => turn,
                None => return,
            },
        };
        let walk = self.review.as_mut().and_then(|panel| panel.walk.take());
        self.open_review(source, None, cx);
        if let Some(panel) = self.review.as_mut() {
            panel.seek = walk.is_some();
            panel.walk = walk;
        }
    }

    /// Puts the sources there are, and the one shown, into the header's picker.
    fn share_review_sources(&self, cx: &mut Context<Self>) {
        let Some(panel) = &self.review else {
            return;
        };
        let (items, selected) = source_items(panel);
        let title = source_title(&panel.source, panel.refs.as_ref());
        self.review_source
            .update(cx, |picker, cx| picker.set(items, selected, title, cx));
    }

    pub fn close_review(&mut self, cx: &mut Context<Self>) {
        self.review = None;
        cx.notify();
    }

    /// The header's button and its shortcut: closes the panel, or opens it on what is not committed yet.
    pub fn toggle_review(&mut self, cx: &mut Context<Self>) {
        match self.review {
            Some(_) => self.close_review(cx),
            None => self.open_review(Source::Uncommitted, None, cx),
        }
    }

    fn load_review(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.review else {
            return;
        };
        let source = panel.source.clone();
        let workspace = self.selected_workspace.clone().unwrap_or_default();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let refs = client.review_refs(&workspace).await.ok();
            let loaded = match &source {
                Source::Turn { session, message } => client.review_turn(session, message).await,
                Source::Uncommitted => client.review_workspace(&workspace, GitSource::Uncommitted, None).await,
                Source::Branch(base) => client.review_workspace(&workspace, GitSource::Branch, Some(base)).await,
                Source::Commit(id) => client.review_workspace(&workspace, GitSource::Commit, Some(id)).await,
                Source::Files(paths) => client.review_workspace(&workspace, GitSource::Files, Some(paths)).await,
            };
            let loaded = loaded.map_err(|error| match &error {
                crate::engine::Error::Refused { code, .. } if code == "not_a_repo" => t("drift.review.notRepo").into(),
                _ => error.to_string(),
            });
            this.update(cx, |this, cx| this.show_review(&source, refs, loaded, cx))
                .ok();
        })
        .detach();
    }

    fn show_review(
        &mut self,
        source: &Source,
        refs: Option<ReviewRefs>,
        loaded: Result<Review, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.review.as_mut().filter(|panel| panel.source == *source) else {
            return;
        };
        let review = loaded.as_ref().ok();
        let files = review.map(diff_files).unwrap_or_default();
        let large: Vec<SharedString> = review
            .into_iter()
            .flat_map(|review| &review.files)
            .filter(|file| file.lines.len() > LARGE_FILE_LINES)
            .map(|file| SharedString::from(file.path.clone()))
            .collect();
        let focus = panel.focus.take().and_then(|focus| {
            review?
                .files
                .iter()
                .find(|file| same_path(&file.path, &focus))
                .map(|file| file.path.clone())
        });
        panel.diff.update(cx, |diff, cx| {
            diff.set_files(files, cx);
            diff.set_files_collapsed(large, true, cx);
            if let Some(path) = &focus {
                diff.scroll_to_file(path, cx);
            }
        });
        panel.refs = refs;
        panel.loaded = Some(loaded);
        panel.all_open = true;
        self.share_review_sources(cx);
        cx.notify();
    }

    fn fold_review(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.review.as_mut() else {
            return;
        };
        panel.all_open = !panel.all_open;
        let collapsed = !panel.all_open;
        panel
            .diff
            .update(cx, |diff, cx| diff.set_all_files_collapsed(collapsed, cx));
        cx.notify();
    }

    pub fn resize_review(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.clamp(NARROWEST, WIDEST).round();
        if width != self.review_width {
            self.review_width = width;
            cx.notify();
        }
    }

    pub fn keep_review_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        self.review_width = saved_width(width);
        self.prefs.update(|prefs| prefs.review_width = width);
        cx.notify();
    }

    /// The panel, when open.
    pub fn render_review(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let walked = self.walked_now(cx);
        self.seek_finding(&walked, cx);
        let panel = self.review.as_ref()?;
        let title = div().flex_1().min_w_0().child(self.review_source.clone());
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .h(reach(40., 52.))
            .pl(reach(16., 8.))
            .pr(reach(8., 4.))
            .border_b_1()
            .border_color(color::edge_soft())
            .child(title)
            .child(
                panel_button("review-refresh", "icons/rotate-ccw.svg", "drift.review.refresh")
                    .on_click(cx.listener(|shell, _, _, cx| shell.load_review(cx))),
            )
            .child(
                panel_button("review-close", "icons/x.svg", "common.close")
                    .on_click(cx.listener(|shell, _, _, cx| shell.close_review(cx))),
            );
        let body = match &panel.loaded {
            None => note(t("drift.review.loading")),
            Some(Err(error)) => note(error),
            Some(Ok(review)) if review.files.is_empty() => note(t("drift.review.empty")),
            Some(Ok(review)) => self.review_body(panel, review, &walked, cx),
        };
        let edge = div()
            .id("review-resize")
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(px(5.))
            .cursor_col_resize()
            .on_drag(ResizePanel, |_, _, _, cx| cx.new(|_| ResizePanel))
            .on_click(cx.listener(|shell, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    shell.keep_review_width(None, cx);
                }
            }));
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_shrink_1()
                .min_w_0()
                .w(px(self.review_width))
                .h_full()
                .border_l_1()
                .map(crate::phone::covering)
                .border_color(color::edge_soft())
                .bg(color::bg())
                .child(header)
                .child(body)
                .child(edge)
                .into_any_element(),
        )
    }

    /// The walk's findings against the review as loaded.
    fn walked_now(&self, cx: &Context<Self>) -> Vec<crate::walk::Walked> {
        let Some(panel) = &self.review else {
            return Vec::new();
        };
        let files = match &panel.loaded {
            Some(Ok(review)) => review.files.as_slice(),
            _ => &[],
        };
        self.walked(panel, files, cx)
    }

    fn review_body(
        &self,
        panel: &ReviewPanel,
        review: &Review,
        walked: &[crate::walk::Walked],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (additions, deletions) = review.files.iter().fold((0, 0), |(added, removed), file| {
            (added + file.additions, removed + file.deletions)
        });
        let count = review.files.len() + review.omitted;
        let key = match count {
            1 => "drift.review.files.one",
            _ => "drift.review.files.other",
        };
        let changed = review.files.iter().any(|file| file.status != FileStatus::Unchanged);
        let totals = changed.then(|| {
            div()
                .flex()
                .gap(px(4.))
                .font_family(type_::code_font())
                .child(div().text_color(color::ok()).child(format!("+{additions}")))
                .child(div().text_color(color::danger()).child(format!("-{deletions}")))
        });
        let fold = match panel.all_open {
            true => "drift.review.collapseAll",
            false => "drift.review.expandAll",
        };
        let summary = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .h(px(36.))
            .px(px(16.))
            .border_b_1()
            .border_color(color::edge_soft())
            .text_size(text_px(12.))
            .child(
                div()
                    .text_color(color::ink_muted())
                    .child(t_with(key, &[("count", &count.to_string())])),
            )
            .children(totals)
            .child(div().flex_1())
            .child(
                div()
                    .id("review-fold")
                    .rounded(corner_px(4.))
                    .px(px(6.))
                    .py(px(2.))
                    .cursor_pointer()
                    .text_color(color::ink_faint())
                    .hover(|button| button.bg(color::hover()).text_color(color::ink()))
                    .child(t(fold))
                    .on_click(cx.listener(|shell, _, _, cx| shell.fold_review(cx))),
            );
        let notes: Rc<HashMap<String, &'static str>> = Rc::new(
            review
                .files
                .iter()
                .filter_map(|file| Some((file.path.clone(), preview_note(file.preview)?)))
                .collect(),
        );
        let locations: Rc<HashMap<String, String>> = Rc::new(
            review
                .files
                .iter()
                .filter(|file| file.status != FileStatus::Deleted)
                .filter_map(|file| Some((file.path.clone(), file.location.clone()?)))
                .collect(),
        );
        let current = panel.walk.as_ref().and_then(|walk| walk.current.as_deref());
        let stepper = (!walked.is_empty()).then(|| self.render_stepper(walked, current, cx));
        let findings = crate::walk::notes(walked, current);
        let (comments, comment_notes) = self.comment_annotations(&review.files);
        let annotations: Vec<DiffAnnotation> = notes
            .keys()
            .map(|path| DiffAnnotation::file(SharedString::from(format!("note-{path}")), path.clone()))
            .chain(crate::walk::annotations(walked))
            .chain(comments)
            .collect();
        let shell = cx.entity().downgrade();
        let (noting, commenting, adding) = (shell.clone(), shell.clone(), shell.clone());
        let diff = Diff::new(&panel.diff)
            // Each file is one hunk over all its lines, so its `@@` header says nothing worth reading.
            .hunk_separator(DiffHunkSeparator::Simple)
            // Given outright: the kit's own measure takes the window's zoom twice. A size under the conversation's code.
            .text_size(text_px(type_::code().size() - 1.))
            .render_header(file_header(shell.clone(), locations))
            .annotations(annotations)
            .render_annotation(move |annotation, _, _| {
                if let Some(note) = crate::walk::note(&findings, annotation.id(), &noting) {
                    return note;
                }
                if let Some(note) = crate::comments::note(&comment_notes, annotation.id(), &commenting) {
                    return note;
                }
                let said = notes.get(annotation.path().as_ref()).map_or("", |key| t(key));
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_faint())
                    .child(said)
                    .into_any_element()
            })
            .on_add_annotation(move |range, window, cx| {
                adding
                    .update(cx, |shell, cx| shell.start_comment(range, window, cx))
                    .ok();
            })
            .flex_1()
            .min_h_0();
        let omitted = (review.omitted > 0).then(|| {
            div()
                .flex_shrink_0()
                .px(px(16.))
                .py(px(8.))
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(t_with(
                    "drift.review.omitted",
                    &[("count", &review.omitted.to_string())],
                ))
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(summary)
            .children(stepper)
            .child(diff)
            .children(omitted)
            .into_any_element()
    }
}

/// What a file's header says: its icon, its name after its folder, what became of it, and how much changed.
fn file_header(
    shell: WeakEntity<Shell>,
    locations: Rc<HashMap<String, String>>,
) -> impl Fn(&DiffFile, &mut Window, &mut App) -> AnyElement {
    move |file, _, _| {
        let path = file.path();
        let (folder, name) = path.split_at(path.rfind('/').map_or(0, |slash| slash + 1));
        let became = match file.status() {
            DiffFileStatus::Added => Some("drift.file.created"),
            DiffFileStatus::Deleted => Some("drift.file.deleted"),
            _ => None,
        };
        let count = |sign: char, count: usize, ink| div().text_color(ink).child(format!("{sign}{count}"));
        let counts = file.has_changes().then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .gap(px(4.))
                .font_family(type_::code_font())
                .child(count('+', file.additions(), color::ok()))
                .child(count('-', file.deletions(), color::danger()))
        });
        // The folder gives way before the name does.
        let folder = div()
            .min_w_0()
            .flex_shrink(1000.)
            .truncate()
            .text_color(color::ink_faint())
            .cut(folder.to_string());
        let name = div().min_w_0().truncate().cut(name.to_string());
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .min_w_0()
            .text_size(text_px(12.))
            .child(crate::filetype::icon(path, 16.))
            .child(div().flex().min_w_0().text_size(text_px(13.)).child(folder).child(name))
            .children(became.map(|key| div().flex_shrink_0().text_color(color::ink_faint()).child(t(key))))
            .child(div().flex_1())
            .children(counts)
            .child(open_file_button(&shell, &locations, path))
            .into_any_element()
    }
}

/// Opens the file on this computer, when where it lives is known and it was not deleted.
fn open_file_button(shell: &WeakEntity<Shell>, locations: &HashMap<String, String>, path: &str) -> AnyElement {
    let Some(location) = locations.get(path).cloned() else {
        return gpui_kit::Empty.into_any_element();
    };
    let shell = shell.clone();
    panel_button(
        SharedString::from(format!("review-open-{path}")),
        "icons/external-link.svg",
        "drift.review.openFile",
    )
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        shell.update(cx, |shell, cx| shell.open_file(&location, None, cx)).ok();
    })
    .into_any_element()
}

fn panel_button(
    id: impl Into<gpui_kit::ElementId>,
    icon: &'static str,
    hint: &'static str,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(reach(28., 44.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()));
    control::hinted(button, t(hint))
}

fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .px(px(16.))
        .py(px(12.))
        .text_size(text_px(14.))
        .text_color(color::ink_faint())
        .child(text.into())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use drift_types::session::review::{FileStatus, Preview, ReviewFile};

    use super::{patch, same_path};

    fn file(status: FileStatus, lines: &[&str]) -> ReviewFile {
        ReviewFile {
            path: "src/a b.rs".into(),
            location: None,
            status,
            additions: 0,
            deletions: 0,
            preview: Preview::Lines,
            lines: lines.iter().map(|line| line.to_string()).collect(),
        }
    }

    #[test]
    fn a_merged_file_becomes_one_hunk_the_kit_reads() {
        let modified = patch(&file(FileStatus::Modified, &[" keep", "-old", "+new", " tail"]));
        let parsed = gpui_kit::component::diff::DiffFile::parse(&modified).expect("a patch");
        assert_eq!((parsed[0].additions(), parsed[0].deletions()), (1, 1));
        assert_eq!(parsed[0].path().as_ref(), "src/a b.rs");
    }

    #[test]
    fn an_added_file_starts_from_nothing() {
        let added = patch(&file(FileStatus::Added, &["+one", "+two"]));
        assert!(added.contains("--- /dev/null\n") && added.contains("@@ -0,0 +1,2 @@"));
        assert!(gpui_kit::component::diff::DiffFile::parse(&added).is_ok());
    }

    #[test]
    fn a_focus_names_a_file_by_its_tail() {
        assert!(same_path("src/a.rs", "C:\\work\\src\\a.rs"));
        assert!(!same_path("src/a.rs", "src/b.rs"));
    }
}
