//! Walking a review's findings in the review panel: each finding placed on its line as a note, and a stepper over
//! the diff to move between them, send the open ones to be fixed, or dismiss one.

use std::collections::HashMap;
use std::rc::Rc;

use drift_engine::session::review::{Preview, ReviewFile};
use drift_engine::session::types::{FindingOutcome, FindingVerdict, ReviewFinding};
use gpui_kit::component::diff::{DiffAnnotation, DiffLinePosition, DiffSide};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, prelude::FluentBuilder as _, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px, type_};
use crate::i18n::{t, t_with};
use crate::review::{ReviewPanel, Source, same_path};

/// How much of a line a finding records, so a longer line still matches its clip.
const RECORDED_CHARS: usize = 400;

/// The findings the panel walks: the report they came in, and the one it is on.
#[derive(Clone)]
pub struct Walk {
    pub part_id: String,
    pub current: Option<String>,
}

/// How a finding's line reads now against what the review recorded.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Anchor {
    Exact,
    /// The recorded text is on another line now.
    Moved,
    /// No line has the recorded text any more.
    Changed,
}

/// A finding of the walk, with where it sits in this review when it is in it.
#[derive(Clone)]
pub struct Walked {
    pub id: String,
    pub finding: ReviewFinding,
    pub outcome: Option<FindingOutcome>,
    pub placed: Option<(DiffLinePosition, Anchor)>,
}

fn same_code(text: &str, code: &str) -> bool {
    let clipped: String = text.chars().take(RECORDED_CHARS).collect();
    clipped.trim_end() == code.trim_end()
}

/// Where `finding` sits in a file's merged lines: the line number on the file as it is now, and how sure that is.
pub fn anchor(finding: &ReviewFinding, lines: &[String]) -> Option<(usize, Anchor)> {
    let current: Vec<&str> = lines
        .iter()
        .filter(|line| !line.starts_with('-'))
        .map(|line| line.get(1..).unwrap_or_default())
        .collect();
    if current.is_empty() {
        return None;
    }
    let wanted = finding.line.map_or(1, |line| line.max(1) as usize);
    let at = wanted.min(current.len()) - 1;
    let Some(code) = &finding.code else {
        return Some((at + 1, Anchor::Exact));
    };
    if wanted <= current.len() && same_code(current[at], code) {
        return Some((at + 1, Anchor::Exact));
    }
    let nearest = (1..current.len())
        .flat_map(|distance| [at.checked_sub(distance), Some(at + distance)])
        .flatten()
        .find(|number| *number < current.len() && same_code(current[*number], code));
    Some(match nearest {
        Some(number) => (number + 1, Anchor::Moved),
        None => (at + 1, Anchor::Changed),
    })
}

fn place(finding: &ReviewFinding) -> String {
    match finding.line {
        Some(line) => format!("{}:{line}", finding.file),
        None => finding.file.clone(),
    }
}

fn outcome_label(outcome: FindingOutcome) -> &'static str {
    t(match outcome {
        FindingOutcome::Fixed => "drift.findings.outcome.fixed",
        FindingOutcome::Skipped => "drift.findings.outcome.skipped",
        FindingOutcome::NoChangeNeeded => "drift.findings.outcome.noChangeNeeded",
    })
}

impl Shell {
    /// `--stage walk`: the panel walking the open conversation's newest review, at its second finding.
    #[cfg(feature = "snapshot")]
    pub fn stage_walk(&mut self, cx: &mut Context<Self>) {
        let Some((part_id, second, files)) = self.transcript.read(cx).newest_report() else {
            return;
        };
        self.walk_findings(part_id, Some(second), files, cx);
    }

    /// Opens the panel at a review's findings: on the files as they are for a codebase review, else on the
    /// branch's changes since the main line, or what is uncommitted without one.
    pub fn walk_findings(
        &mut self,
        part_id: String,
        current: Option<String>,
        files: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        let walk = Walk { part_id, current };
        if let Some(files) = files {
            self.open_review(Source::Files(files.join("\n")), None, cx);
            return self.start_walk(walk, cx);
        }
        let workspace = self.selected_workspace.clone().unwrap_or_default();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let refs = client.review_refs(&workspace).await.ok();
            let base = refs.as_ref().and_then(crate::review::default_base).map(str::to_string);
            this.update(cx, |this, cx| {
                let source = base.map_or(Source::Uncommitted, Source::Branch);
                this.open_review(source, None, cx);
                this.start_walk(walk, cx);
            })
            .ok();
        })
        .detach();
    }

    fn start_walk(&mut self, walk: Walk, cx: &mut Context<Self>) {
        if let Some(panel) = self.review.as_mut() {
            panel.walk = Some(walk);
            panel.seek = true;
        }
        cx.notify();
    }

    /// The walk's findings that are not dismissed, each placed in the review's files when it is in them.
    pub fn walked(&self, panel: &ReviewPanel, files: &[ReviewFile], cx: &Context<Self>) -> Vec<Walked> {
        let Some(walk) = &panel.walk else {
            return Vec::new();
        };
        let report = self.transcript.read(cx).report(&walk.part_id);
        report
            .into_iter()
            .map(|(id, finding, outcome)| {
                let file = files
                    .iter()
                    .find(|file| file.preview == Preview::Lines && same_path(&file.path, &finding.file));
                let placed = file.and_then(|file| {
                    let (line, anchored) = anchor(&finding, &file.lines)?;
                    let position = DiffLinePosition::new(file.path.clone(), DiffSide::Modified, line);
                    Some((position, anchored))
                });
                Walked {
                    id,
                    finding,
                    outcome,
                    placed,
                }
            })
            .collect()
    }

    fn select_finding(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if let Some(walk) = self.review.as_mut().and_then(|panel| panel.walk.as_mut()) {
            walk.current = id;
        }
        if let Some(panel) = self.review.as_mut() {
            panel.seek = true;
        }
        cx.notify();
    }

    fn dismiss_finding(&mut self, id: String, next: Option<String>, cx: &mut Context<Self>) {
        self.dismissed_findings.insert(id);
        let dismissed = self.dismissed_findings.clone();
        self.transcript
            .update(cx, |transcript, cx| transcript.set_dismissed(dismissed, cx));
        self.select_finding(next, cx);
    }

    fn stop_walk(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.review.as_mut() {
            panel.walk = None;
        }
        cx.notify();
    }

    /// Scrolls the diff to the finding the walk just moved to, once.
    pub fn seek_finding(&mut self, walked: &[Walked], cx: &mut Context<Self>) {
        let Some(panel) = self
            .review
            .as_mut()
            .filter(|panel| panel.seek && panel.loaded.is_some())
        else {
            return;
        };
        panel.seek = false;
        let chosen = panel.walk.as_ref().and_then(|walk| walk.current.clone());
        let current = walked
            .iter()
            .find(|item| Some(&item.id) == chosen.as_ref())
            .or(walked.first());
        if let Some((position, _)) = current.and_then(|item| item.placed.clone()) {
            panel.diff.update(cx, |diff, cx| diff.scroll_to_line(position, cx));
        }
    }

    /// Finding N of M with the one it is on, previous and next, Apply fixes for every open finding, and Dismiss.
    pub fn render_stepper(&self, walked: &[Walked], current: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let position = walked
            .iter()
            .position(|item| Some(item.id.as_str()) == current)
            .unwrap_or(0);
        let neighbour = |by: isize| {
            position
                .checked_add_signed(by)
                .and_then(|at| walked.get(at))
                .map(|item| item.id.clone())
        };
        let (previous, next) = (neighbour(-1), neighbour(1));
        let step = |id: &'static str, icon: &'static str, hint: &'static str, to: Option<String>| {
            let enabled = to.is_some();
            let button = div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(corner_px(6.))
                .when(!enabled, |button| button.opacity(0.4))
                .when(enabled, |button| {
                    button.cursor_pointer().hover(|button| button.bg(color::raised()))
                })
                .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if to.is_some() {
                        shell.select_finding(to.clone(), cx);
                    }
                }));
            control::hinted(button, t(hint))
        };
        let open: Vec<&ReviewFinding> = walked
            .iter()
            .filter(|item| item.outcome.is_none())
            .map(|item| &item.finding)
            .collect();
        let apply = (!open.is_empty()).then(|| {
            let prompt = crate::transcript::fix_prompt(&open);
            text_button("walk-apply", "drift.findings.apply")
                .on_click(cx.listener(move |shell, _, _, cx| shell.send_text(prompt.clone(), cx)))
        });
        let dismiss = walked.get(position).map(|item| {
            let (id, after) = (item.id.clone(), next.clone().or(previous.clone()));
            text_button("walk-dismiss", "drift.findings.dismiss")
                .on_click(cx.listener(move |shell, _, _, cx| shell.dismiss_finding(id.clone(), after.clone(), cx)))
        });
        let close = control::hinted(
            div()
                .id("walk-close")
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(corner_px(6.))
                .cursor_pointer()
                .hover(|button| button.bg(color::raised()))
                .child(
                    svg()
                        .path("icons/x.svg")
                        .size(icon_px(14.))
                        .text_color(color::ink_faint()),
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.stop_walk(cx))),
            t("drift.findings.close"),
        );
        let step_label = t_with(
            "drift.findings.step",
            &[
                ("index", &(position + 1).to_string()),
                ("count", &walked.len().to_string()),
            ],
        );
        let controls = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .child(div().flex_shrink_0().text_color(color::ink_muted()).child(step_label))
            .child(step(
                "walk-previous",
                "icons/chevron-left.svg",
                "drift.findings.previous",
                previous,
            ))
            .child(step(
                "walk-next",
                "icons/chevron-right.svg",
                "drift.findings.next",
                next,
            ))
            .child(div().flex_1())
            .children(apply)
            .children(dismiss)
            .child(close);
        let shown = walked.get(position).map(|item| {
            let finding = &item.finding;
            let outside = item.placed.is_none().then(|| {
                div()
                    .flex_shrink_0()
                    .text_color(color::ink_faint())
                    .child(t("drift.findings.notInDiff"))
            });
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(type_::code_font())
                        .text_color(color::ink_faint())
                        .child(place(finding)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(color::ink())
                        .child(finding.short_summary.clone().unwrap_or_else(|| finding.summary.clone())),
                )
                .children(outside)
        });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color::edge_soft())
            .text_size(text_px(12.))
            .child(controls)
            .children(shown)
            .into_any_element()
    }
}

fn text_button(id: &'static str, label: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .rounded(corner_px(4.))
        .px(px(6.))
        .py(px(2.))
        .cursor_pointer()
        .text_color(color::ink_faint())
        .hover(|button| button.bg(color::raised()).text_color(color::ink()))
        .child(t(label))
}

/// Each placed finding as a note under its line, keyed by the annotation's name.
pub fn annotations(walked: &[Walked]) -> Vec<DiffAnnotation> {
    walked
        .iter()
        .filter_map(|item| {
            let (position, _) = item.placed.clone()?;
            Some(DiffAnnotation::line(
                SharedString::from(format!("finding-{}", item.id)),
                position,
            ))
        })
        .collect()
}

/// Renders a finding's note for its annotation; none for an annotation that is not a finding's.
pub type Notes = Rc<HashMap<String, (Walked, bool)>>;

pub fn notes(walked: &[Walked], current: Option<&str>) -> Notes {
    let current = current.or(walked.first().map(|item| item.id.as_str()));
    Rc::new(
        walked
            .iter()
            .map(|item| {
                (
                    format!("finding-{}", item.id),
                    (item.clone(), Some(item.id.as_str()) == current),
                )
            })
            .collect(),
    )
}

/// A finding under its line: what fails and how, and a warning when the line moved or changed since the review.
pub fn note(notes: &Notes, id: &ElementId, shell: &WeakEntity<Shell>) -> Option<AnyElement> {
    let ElementId::Name(name) = id else {
        return None;
    };
    let (item, current) = notes.get(name.as_ref())?;
    let finding = &item.finding;
    let verdict = (finding.verdict == Some(FindingVerdict::Plausible)).then(|| t("drift.findings.plausible"));
    let tags: Vec<&str> = [finding.category.as_deref(), verdict, item.outcome.map(outcome_label)]
        .into_iter()
        .flatten()
        .collect();
    let warning = item
        .placed
        .as_ref()
        .map(|(_, anchored)| *anchored)
        .filter(|anchored| *anchored != Anchor::Exact && item.outcome != Some(FindingOutcome::Fixed))
        .map(|anchored| {
            let key = match anchored {
                Anchor::Moved => "drift.findings.moved",
                _ => "drift.findings.changed",
            };
            div()
                .mt(px(4.))
                .text_size(text_px(11.))
                .text_color(color::warn())
                .child(t(key))
        });
    let (shell, id) = (shell.clone(), item.id.clone());
    let card = div()
        .id(SharedString::from(format!("note-{}", item.id)))
        .w_full()
        .rounded(corner_px(8.))
        .border_1()
        .border_color(match current {
            true => color::accent().opacity(0.7),
            false => color::edge(),
        })
        .bg(color::surface())
        .px(px(12.))
        .py(px(8.))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            shell
                .update(cx, |shell, cx| shell.select_finding(Some(id.clone()), cx))
                .ok();
        })
        .when(!tags.is_empty(), |card| {
            card.child(
                div()
                    .text_size(text_px(11.))
                    .text_color(color::ink_faint())
                    .child(tags.join(" · ")),
            )
        })
        .child(
            div()
                .mt(px(2.))
                .text_size(text_px(13.))
                .text_color(color::ink())
                .child(finding.summary.clone()),
        )
        .when(!finding.failure_scenario.is_empty(), |card| {
            card.child(
                div()
                    .mt(px(4.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_muted())
                    .child(finding.failure_scenario.clone()),
            )
        })
        .children(warning);
    Some(
        div()
            .px(px(16.))
            .py(px(6.))
            .font_family(type_::ui_font())
            .child(card)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use drift_engine::session::types::ReviewFinding;

    use super::{Anchor, anchor};

    fn finding(line: u32, code: Option<&str>) -> ReviewFinding {
        serde_json::from_value(serde_json::json!({
            "file": "a.rs", "line": line, "summary": "s", "failureScenario": "", "code": code,
        }))
        .expect("a finding")
    }

    fn lines() -> Vec<String> {
        [" one", "-gone", "+two", " three"].map(String::from).to_vec()
    }

    #[test]
    fn a_finding_whose_line_still_reads_the_same_is_exact() {
        assert_eq!(anchor(&finding(2, Some("two")), &lines()), Some((2, Anchor::Exact)));
    }

    #[test]
    fn a_finding_whose_text_moved_follows_it() {
        assert_eq!(anchor(&finding(1, Some("three")), &lines()), Some((3, Anchor::Moved)));
    }

    #[test]
    fn a_finding_whose_text_is_gone_keeps_its_line_marked_changed() {
        assert_eq!(
            anchor(&finding(9, Some("nowhere")), &lines()),
            Some((3, Anchor::Changed))
        );
    }
}
