//! The card a code review leaves in the transcript in place of its `report_findings` call: its findings by file, what
//! became of each by later reports, and what to do next.

use drift_engine::session::types::{FindingOutcome, FindingVerdict, Part, PartRow, ReviewFinding, ToolStatus};
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px, svg,
};

use super::{Scene, Transcript, TranscriptEvent};
use crate::design::{color, control, type_};
use crate::i18n::{t, t_with};
use crate::tools::Call;

/// What became of a finding, in the order the card tallies them.
const OUTCOMES: [(FindingOutcome, &str, &str); 3] = [
    (
        FindingOutcome::Fixed,
        "drift.findings.outcome.fixed",
        "drift.findings.tally.fixed",
    ),
    (
        FindingOutcome::Skipped,
        "drift.findings.outcome.skipped",
        "drift.findings.tally.skipped",
    ),
    (
        FindingOutcome::NoChangeNeeded,
        "drift.findings.outcome.noChangeNeeded",
        "drift.findings.tally.noChangeNeeded",
    ),
];

fn findings<'a>(call: &Call<'a>) -> &'a [ReviewFinding] {
    call.meta.and_then(|meta| meta.findings.as_deref()).unwrap_or_default()
}

/// A finished review's own report; one that only records outcomes of earlier findings shows on their card instead.
pub fn is_card(call: &Call) -> bool {
    let found = findings(call);
    call.name == "report_findings"
        && call.status == ToolStatus::Done
        && !(!found.is_empty() && found.iter().all(|finding| finding.outcome.is_some()))
}

impl Transcript {
    /// Each finding's outcome: its own, else the one the latest later report gives the same finding.
    fn outcomes(&self, part_id: &str, found: &[ReviewFinding]) -> Vec<Option<FindingOutcome>> {
        let reports: Vec<&[ReviewFinding]> = self
            .messages
            .iter()
            .flat_map(|message| &message.parts)
            .skip_while(|row| row.id != part_id)
            .skip(1)
            .filter_map(|row| Call::of(&row.part))
            .filter(|call| call.name == "report_findings" && call.status == ToolStatus::Done)
            .map(|call| findings(&call))
            .collect();
        let later = |same: &dyn Fn(&ReviewFinding) -> bool| {
            reports
                .iter()
                .flat_map(|report| report.iter())
                .filter(|later| same(later))
                .filter_map(|later| later.outcome)
                .last()
        };
        found
            .iter()
            .map(|finding| {
                finding
                    .outcome
                    .or_else(|| later(&|later| later.file == finding.file && later.summary == finding.summary))
                    .or_else(|| later(&|later| later.file == finding.file && later.line == finding.line))
            })
            .collect()
    }

    /// The cards whose outcomes a report just arrived for.
    pub(super) fn remeasure_reports(&self, cx: &mut gpui_kit::Context<Self>) {
        let reporting: Vec<usize> = (0..self.messages.len())
            .filter(|index| {
                self.messages[*index]
                    .parts
                    .iter()
                    .any(|row| matches!(&row.part, Part::ToolCall { name, .. } if name == "report_findings"))
            })
            .collect();
        for index in reporting {
            self.remeasure_flow(index, cx);
        }
    }
}

/// The prompt Apply fixes sends: each open finding, then what to do and how to report it.
fn fix_prompt(found: &[&ReviewFinding]) -> String {
    let listed = found.iter().enumerate().map(|(at, finding)| {
        let place = match finding.line {
            Some(line) => format!("{}:{line}", finding.file),
            None => finding.file.clone(),
        };
        let scenario = match finding.failure_scenario.is_empty() {
            true => String::new(),
            false => format!("\n   {}", finding.failure_scenario),
        };
        format!("{}. {place} - {}{scenario}", at + 1, finding.summary)
    });
    std::iter::once(t("drift.findings.applyPrompt").to_string())
        .chain(listed)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn heading(call: &Call, count: usize) -> String {
    let codebase = call.meta.and_then(|meta| meta.scope.as_deref()) == Some("codebase");
    let title = t(match codebase {
        true => "drift.findings.titleCodebase",
        false => "drift.findings.title",
    });
    let counted = match count {
        0 => t("drift.findings.none").to_string(),
        1 => t_with("drift.findings.count.one", &[("count", "1")]),
        _ => t_with("drift.findings.count.other", &[("count", &count.to_string())]),
    };
    let level = call
        .meta
        .and_then(|meta| meta.level.as_deref())
        .filter(|level| !level.is_empty());
    [Some(title), level, Some(counted.as_str())]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn tally(outcomes: &[Option<FindingOutcome>]) -> Option<String> {
    let said: Vec<String> = OUTCOMES
        .iter()
        .filter_map(|(outcome, _, key)| {
            let count = outcomes.iter().filter(|found| **found == Some(*outcome)).count();
            (count > 0).then(|| t_with(key, &[("count", &count.to_string())]))
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" · "))
}

fn finding_row(id: String, finding: &ReviewFinding, outcome: Option<FindingOutcome>) -> AnyElement {
    let fixed = outcome == Some(FindingOutcome::Fixed);
    let said = finding.short_summary.as_deref().unwrap_or(&finding.summary).to_string();
    let badge = outcome
        .and_then(|outcome| OUTCOMES.iter().find(|(known, ..)| *known == outcome))
        .map(|(_, key, _)| {
            div()
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(match fixed {
                    true => color::ok(),
                    false => color::ink_faint(),
                })
                .child(t(key))
        });
    let row = div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .rounded(px(6.))
        .py(px(4.))
        .pr(px(8.))
        .pl(px(32.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(fixed, |said| said.text_color(color::ink_faint()).line_through())
                .child(said),
        )
        .children(finding.line.map(|line| {
            div()
                .flex_shrink_0()
                .font_family(type_::CODE_FONT)
                .text_size(px(12.))
                .text_color(color::ink_faint())
                .child(format!(":{line}"))
        }))
        .children((finding.verdict == Some(FindingVerdict::Plausible)).then(|| {
            div()
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(color::ink_faint())
                .child(t("drift.findings.plausible"))
        }))
        .child(div().flex_1())
        .children(badge);
    let tip = [finding.summary.as_str(), finding.failure_scenario.as_str()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    control::hinted(row, tip).into_any_element()
}

fn file_heading(file: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .px(px(8.))
        .pt(px(4.))
        .text_size(px(12.))
        .text_color(color::ink_faint())
        .child(
            svg()
                .path("icons/file-text.svg")
                .size(px(16.))
                .flex_shrink_0()
                .text_color(color::ink_faint()),
        )
        .child(div().min_w_0().truncate().child(file.to_string()))
        .into_any_element()
}

fn action(id: String, label: &'static str, bordered: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(SharedString::from(id))
        .rounded(px(6.))
        .px(px(8.))
        .py(px(4.))
        .text_size(px(12.))
        .cursor_pointer()
        .map(|button| match bordered {
            true => button
                .border_1()
                .border_color(color::edge())
                .text_color(color::ink_muted())
                .hover(|button| button.bg(color::raised())),
            false => button
                .text_color(color::ink_faint())
                .hover(|button| button.bg(color::raised()).text_color(color::ink())),
        })
        .child(t(label))
}

/// The review's card: a heading with its tally, the findings grouped by file, Apply fixes and Re-run.
pub fn card(scene: &Scene, row: &PartRow, call: &Call) -> AnyElement {
    let found = findings(call);
    let outcomes = scene.transcript.outcomes(&row.id, found);
    let mut files: Vec<(&str, Vec<usize>)> = Vec::new();
    for (at, finding) in found.iter().enumerate() {
        match files.iter_mut().find(|(file, _)| *file == finding.file) {
            Some((_, members)) => members.push(at),
            None => files.push((&finding.file, vec![at])),
        }
    }
    let rows = files.into_iter().flat_map(|(file, members)| {
        std::iter::once(file_heading(file)).chain(
            members
                .into_iter()
                .map(|at| finding_row(format!("finding-{}-{at}", row.id), &found[at], outcomes[at])),
        )
    });
    let open: Vec<&ReviewFinding> = found
        .iter()
        .zip(&outcomes)
        .filter(|(_, outcome)| outcome.is_none())
        .map(|(finding, _)| finding)
        .collect();
    let entity = scene.entity.clone();
    let apply = (!open.is_empty()).then(|| {
        let prompt = fix_prompt(&open);
        action(format!("apply-{}", row.id), "drift.findings.apply", true).on_click(move |_, _, cx| {
            entity.update(cx, |_, cx| cx.emit(TranscriptEvent::Send(prompt.clone())));
        })
    });
    let codebase = call.meta.and_then(|meta| meta.scope.as_deref()) == Some("codebase");
    let scoped = call.meta.and_then(|meta| meta.path.clone()).filter(|_| codebase);
    let arguments = [call.meta.and_then(|meta| meta.level.clone()), scoped]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let name = match codebase {
        true => "audit",
        false => "review",
    };
    let entity = scene.entity.clone();
    let rerun = (!scene.transcript.running).then(|| {
        action(format!("rerun-{}", row.id), "drift.findings.rerun", false).on_click(move |_, _, cx| {
            let event = TranscriptEvent::RunCommand {
                name: name.into(),
                arguments: arguments.clone(),
            };
            entity.update(cx, |_, cx| cx.emit(event));
        })
    });

    div()
        .flex()
        .flex_col()
        .rounded(px(8.))
        .border_1()
        .border_color(color::edge().opacity(0.7))
        .p(px(6.))
        .text_size(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .px(px(8.))
                .py(px(4.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(color::ink_muted())
                        .child(heading(call, found.len())),
                )
                .children(tally(&outcomes).map(|said| {
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(color::ink_faint())
                        .child(said)
                })),
        )
        .children(rows)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .pt(px(6.))
                .pb(px(2.))
                .children(apply)
                .children(rerun),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fix_prompt_lists_each_finding_with_its_place() {
        let finding = ReviewFinding {
            file: "src/a.rs".into(),
            line: Some(12),
            summary: "Off by one".into(),
            short_summary: None,
            failure_scenario: "The last item is skipped".into(),
            category: None,
            verdict: None,
            outcome: None,
            code: None,
        };
        let prompt = fix_prompt(&[&finding]);
        assert!(prompt.ends_with("1. src/a.rs:12 - Off by one\n   The last item is skipped"));
    }
}
