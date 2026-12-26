//! The card of a question the model asks: its answers as a numbered list, one's own typed at the end.

use drift_types::question::{Question, Request};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, StyledText, div,
    prelude::FluentBuilder as _, svg,
};

use super::{Draft, Progress, row};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, corner_px, icon_px, motion, px, reach, text_px};
use crate::dock::stacked;
use crate::i18n::{t, t_with};
use crate::wheel;

/// The height of everything on screen with a question's choices: the header, the composer and the card's own rows.
const AROUND: f32 = 320.;

pub fn card(shell: &Shell, request: &Request, thread: Option<AnyElement>, cx: &mut Context<Shell>) -> AnyElement {
    let blank = Progress::default();
    let progress = shell.attention.progress.get(&request.id).unwrap_or(&blank);
    let step = progress.step.min(request.questions.len().saturating_sub(1));
    let Some(question) = request.questions.get(step) else {
        return div().into_any_element();
    };
    let draft = progress.draft();

    let card = stacked(div(), shell.prefs.cards.separate)
        .w_full()
        .max_w(px(crate::transcript::COLUMN))
        .rounded(corner_px(12.))
        .border_1()
        .border_color(color::edge_strong())
        .bg(color::surface())
        .shadow_lg()
        .overflow_hidden()
        .children(stack_strip(shell, cx))
        .child(header(request, progress, step, thread, cx))
        .when(!progress.folded, |card| {
            card.child(options(shell, question, &draft, progress.locked(), cx))
                .child(last_row(shell, request, progress, step, cx))
                .children(delivery_note(progress))
        });

    motion::rise_in(card, SharedString::from(format!("ask-{}", request.id)), motion::ENTER).into_any_element()
}

/// A small button of the card's header; without a click it is faded.
fn small(id: &'static str, icon: &'static str, hint: &'static str, works: bool) -> Stateful<Div> {
    let button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(reach(22., 34.))
        .rounded(corner_px(5.))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_muted()));
    match works {
        true => control::hinted(button, t(hint))
            .cursor_pointer()
            .hover(|button| button.bg(color::hover())),
        false => button.opacity(0.3),
    }
}

/// The question, the way to the others of its request, and what folds or dismisses it.
fn header(
    request: &Request,
    progress: &Progress,
    step: usize,
    thread: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let question = &request.questions[step];
    let count = request.questions.len();
    let folded = progress.folded;
    let steps = (count > 1 && !folded).then(|| {
        let to = |button: Stateful<Div>, target: usize, cx: &mut Context<Shell>| {
            button.on_click(cx.listener(move |shell, _, _, cx| {
                shell.attention.step_to(target);
                cx.notify();
            }))
        };
        let (first, last) = (step == 0, step + 1 == count);
        div()
            .flex()
            .items_center()
            .child(
                small("ask-back", "icons/chevron-left.svg", "common.goBack", !first)
                    .when(!first, |button| to(button, step - 1, cx)),
            )
            .child(
                div()
                    .px(px(2.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_muted())
                    .child(format!("{}/{count}", step + 1)),
            )
            .child(
                small(
                    "ask-forward",
                    "icons/chevron-right.svg",
                    "dialog.releaseNotes.action.next",
                    !last,
                )
                .when(!last, |button| to(button, step + 1, cx)),
            )
    });
    let fold = match folded {
        true => small("ask-fold", "icons/chevron-up.svg", "drift.question.expand", true),
        false => small("ask-fold", "icons/chevron-down.svg", "drift.question.collapse", true),
    }
    .on_click(cx.listener(|shell, _, _, cx| shell.fold_question(cx)));
    let dismiss = small("ask-dismiss", "icons/x.svg", "common.dismiss", true)
        .on_click(cx.listener(|shell, _, _, cx| shell.answer_question(None, cx)));

    let faint = |text: &'static str| div().child(t(text));
    let below: Vec<AnyElement> = [
        question
            .multiple
            .then(|| faint("drift.question.selectMultiple").into_any_element()),
        request
            .is_async
            .then(|| faint("drift.question.asyncHint").into_any_element()),
        thread,
    ]
    .into_iter()
    .flatten()
    .collect();
    let below = (!folded && !below.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(12.))
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .children(below)
    });

    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .pl(px(14.))
        .pr(px(8.))
        .pt(px(8.))
        .pb(px(if folded { 8. } else { 4. }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_height(text_px(22.))
                .child(
                    div()
                        .text_size(text_px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::ink())
                        .when(folded, |text| text.truncate())
                        .child(question.question.clone()),
                )
                .children(below),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .children(steps)
                .child(fold)
                .child(dismiss),
        )
        .into_any_element()
}

/// An answer's number, filled in once it is chosen.
fn number(number: usize, chosen: bool) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(18.))
        .mt(px(1.))
        .rounded(corner_px(5.))
        .text_size(text_px(11.))
        .font_weight(FontWeight::MEDIUM)
        .map(|mark| match chosen {
            true => mark.bg(color::accent()).text_color(color::accent_ink()),
            false => mark.bg(color::selected()).text_color(color::ink_muted()),
        })
        .child(number.to_string())
}

fn options(shell: &Shell, question: &Question, draft: &Draft, locked: bool, cx: &mut Context<Shell>) -> AnyElement {
    let rows = question.options.iter().enumerate().map(|(index, option)| {
        let chosen = draft.selected.contains(&option.label);
        let text = match option.description.is_empty() {
            true => option.label.clone(),
            false => format!("{}   {}", option.label, option.description),
        };
        let label = HighlightStyle {
            color: Some(color::ink()),
            font_weight: Some(FontWeight::MEDIUM),
            ..Default::default()
        };
        row(SharedString::from(format!("ask-option-{index}")), chosen)
            .when(!locked, |row| {
                row.on_click(cx.listener(move |shell, _, _, cx| {
                    shell.attention.choose(index);
                    cx.notify();
                }))
            })
            .child(number(index + 1, chosen))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color::ink_muted())
                    .child(StyledText::new(text).with_highlights([(0..option.label.len(), label)])),
            )
    });

    let list = div()
        .id("ask-options")
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(6.))
        .max_h(shell.room.left(px(AROUND), px(96.), px(416.)))
        .overflow_y_scroll()
        .children(rows);
    motion::fade_in(
        div().child(wheel::nested(list)),
        SharedString::from(format!("ask-{}", question.question)),
        motion::ENTER,
    )
    .into_any_element()
}

/// The answer the user types, if the question takes one, and the button that goes on.
fn last_row(shell: &Shell, request: &Request, progress: &Progress, step: usize, cx: &mut Context<Shell>) -> AnyElement {
    let question = &request.questions[step];
    let draft = progress.draft();
    let input = &shell.attention.custom;
    let custom = question.custom.then(|| {
        let focus = input.clone();
        div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .child(
                number(question.options.len() + 1, draft.custom_selected)
                    .mt(px(0.))
                    .id("ask-custom")
                    .cursor_pointer()
                    .on_click(move |_, window, cx| focus.update(cx, |input, cx| input.focus(window, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text_px(14.))
                    .child(Input::new(input).appearance(false).disabled(progress.locked())),
            )
    });

    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .pl(px(15.))
        .pr(px(8.))
        .pt(px(2.))
        .pb(px(8.))
        .children(custom)
        .child(go_on(request, progress, step, !draft.answer().is_empty(), cx))
        .into_any_element()
}

fn go_on(
    request: &Request,
    progress: &Progress,
    step: usize,
    answered: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let retrying = progress.sent.is_some();
    let label = match (progress.sending, retrying, step + 1 < request.questions.len()) {
        (true, _, _) => "drift.question.sending",
        (false, true, _) => "session.question.retryOriginal",
        (false, false, true) => "dialog.releaseNotes.action.next",
        (false, false, false) => "common.submit",
    };
    let button = control::button("ask-submit", t(label), Tone::Solid).py(reach(5., 9.));
    match !progress.sending && (retrying || answered) {
        true => button.on_click(cx.listener(|shell, _, _, cx| shell.advance_question(cx))),
        false => control::disabled(button),
    }
}

/// What became of an answer that could not be confirmed sent.
fn delivery_note(progress: &Progress) -> Option<AnyElement> {
    let (key, ink) = match (progress.sent.is_some(), progress.failed) {
        (true, _) => ("session.question.deliveryUnconfirmed", color::ink_muted()),
        (false, true) => ("drift.question.sendFailed", color::danger()),
        (false, false) => return None,
    };
    Some(
        div()
            .px(px(16.))
            .pb(px(12.))
            .text_size(text_px(12.))
            .text_color(ink)
            .child(t(key))
            .into_any_element(),
    )
}

/// Steps through the waiting requests when there is more than one.
fn stack_strip(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let attention = &shell.attention;
    let total = attention.questions.len();
    if total < 2 {
        return None;
    }
    let shown = attention.question()?;
    let position = attention.questions.iter().position(|request| request.id == shown.id)? + 1;
    let step = |name: &'static str, icon: &'static str, hint: &'static str, target: Option<String>| {
        let button = div()
            .id(name)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(corner_px(4.))
            .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_muted()));
        let Some(target) = target else {
            return button.opacity(0.3);
        };
        control::hinted(button, t(hint))
            .cursor_pointer()
            .hover(|button| button.bg(color::hover()))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.attention.focused = Some(target.clone());
                cx.notify();
            }))
    };
    let previous = step(
        "ask-previous",
        "icons/chevron-left.svg",
        "drift.question.stack.previous",
        attention.neighbour(-1),
    );
    let next = step(
        "ask-next",
        "icons/chevron-right.svg",
        "drift.question.stack.next",
        attention.neighbour(1),
    );
    let place = t_with(
        "drift.question.stack.position",
        &[("current", &position.to_string()), ("total", &total.to_string())],
    );
    let picker = stack_picker(shell, &shown.id, cx);

    Some(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(color::edge())
            .bg(color::raised().opacity(0.4))
            .child(previous)
            .child(
                div()
                    .px(px(4.))
                    .text_size(text_px(12.))
                    .text_color(color::ink_muted())
                    .child(format!("{}  {place}", t("drift.question.stack.pick"))),
            )
            .child(next)
            .child(div().ml_auto().min_w_0().child(picker))
            .into_any_element(),
    )
}

/// The waiting requests, each by what it asks and the thread it came from, any of which can come forward.
fn stack_picker(shell: &Shell, shown: &str, cx: &mut Context<Shell>) -> AnyElement {
    let items: Vec<(String, String, String)> = shell
        .attention
        .questions
        .iter()
        .map(|request| {
            let title = request
                .questions
                .first()
                .map(|question| question.header.clone())
                .filter(|header| !header.is_empty())
                .unwrap_or_else(|| t_with("drift.question.number", &[("number", "1")]));
            let thread = shell
                .session(&request.session_id)
                .map(|session| session.title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| t("drift.composer.anotherThread").to_string());
            let detail = match request.is_async {
                true => thread,
                false => format!("{} · {thread}", t("drift.question.blocking")),
            };
            (request.id.clone(), title, detail)
        })
        .collect();
    let current = items
        .iter()
        .find(|(id, ..)| id == shown)
        .map(|(_, title, _)| title.clone())
        .unwrap_or_default();
    let (shell, shown) = (cx.entity().downgrade(), shown.to_string());
    Button::new("ask-pick")
        .ghost()
        .xsmall()
        .label(current)
        .dropdown_caret(true)
        .tooltip(t("drift.question.stack.pick"))
        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, move |menu, _, _| {
            let menu = menu.min_w(px(352.)).max_w(px(352.)).scrollable(true);
            items.iter().fold(menu, |menu, (id, title, detail)| {
                let (title, detail) = (title.clone(), detail.clone());
                let (shell, id) = (shell.clone(), id.clone());
                let item = PopupMenuItem::element(move |_, _| {
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().truncate().child(title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(text_px(12.))
                                .text_color(color::ink_faint())
                                .child(detail.clone()),
                        )
                })
                .checked(id == shown)
                .on_click(move |_, _, cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.attention.focused = Some(id.clone());
                            cx.notify();
                        })
                        .ok();
                });
                menu.item(item)
            })
        })
        .into_any_element()
}
