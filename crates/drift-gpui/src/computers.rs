//! The computers this device drives: the ones it is linked with, those nearby, and asking one to accept it. While its
//! user decides, both screens show a code, which they compare so no other device can stand in between.

use drift_types::remote::{Computer, Listed, Nearby, Waiting};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window, div, prelude::FluentBuilder as _,
};

use crate::design::control::{self, Tone};
use crate::design::{Cut as _, color, corner_px, px, reach, text_px, type_};
use crate::host::computers;
use crate::i18n::{t, t_with};

pub enum Said {
    /// This computer was chosen, and answers.
    Chosen(String),
    Forgotten(String),
}

pub struct Computers {
    listed: Option<Listed>,
    nearby: Option<Result<Vec<Nearby>, String>>,
    address: Entity<InputState>,
    /// The computer being reached or asked, by its id or address.
    busy: Option<String>,
    waiting: Option<Waiting>,
    /// The computer whose Forget was pressed once.
    forgetting: Option<String>,
    problem: Option<String>,
    /// The answer waited for; dropped, it is no longer.
    _answer: Option<Task<()>>,
    _typing: Subscription,
}

impl EventEmitter<Said> for Computers {}

impl Computers {
    pub fn new(problem: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t("drift.connect.addressPlaceholder")));
        let typing = cx.subscribe(&address, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.ask_typed(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let mut this = Self {
            listed: None,
            nearby: None,
            address,
            busy: None,
            waiting: None,
            forgetting: None,
            problem,
            _answer: None,
            _typing: typing,
        };
        this.read(cx);
        this.look(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let listed = computers::list();
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            this.update(cx, |this, cx| {
                match listed {
                    Ok(listed) => this.listed = Some(listed),
                    Err(error) => this.problem = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Looks for computers on this device's networks.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.nearby = None;
        let nearby = computers::nearby();
        cx.spawn(async move |this, cx| {
            let nearby = nearby.await;
            this.update(cx, |this, cx| {
                this.nearby = Some(nearby);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn open(&mut self, id: String, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.problem = None;
        let reached = computers::choose(id.clone());
        self.busy = Some(id.clone());
        cx.spawn(async move |this, cx| {
            let reached = reached.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                match reached {
                    Ok(()) => cx.emit(Said::Chosen(id)),
                    Err(error) => this.problem = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn forget(&mut self, id: String, cx: &mut Context<Self>) {
        if self.forgetting.as_ref() != Some(&id) {
            self.forgetting = Some(id);
            return cx.notify();
        }
        self.forgetting = None;
        let forgotten = computers::forget(id.clone());
        cx.spawn(async move |this, cx| {
            let forgotten = forgotten.await;
            this.update(cx, |this, cx| {
                match forgotten {
                    Ok(()) => cx.emit(Said::Forgotten(id)),
                    Err(error) => this.problem = Some(error),
                }
                this.read(cx);
                this.look(cx);
            })
            .ok();
        })
        .detach();
    }

    fn ask_typed(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value().trim().to_string();
        if !address.is_empty() {
            self.ask(address, cx);
        }
    }

    /// Asks the computer at `address` to accept this device, and opens it once it does.
    fn ask(&mut self, address: String, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.waiting.is_some() {
            return;
        }
        self.problem = None;
        let asked = computers::ask(address.clone());
        self.busy = Some(address);
        self._answer = Some(cx.spawn(async move |this, cx| {
            let asked = asked.await;
            let waiting = this.update(cx, |this, cx| {
                this.busy = None;
                cx.notify();
                match asked {
                    Ok(waiting) => {
                        this.waiting = Some(waiting.clone());
                        Some(waiting)
                    }
                    Err(error) => {
                        this.problem = Some(error);
                        None
                    }
                }
            });
            let Ok(Some(waiting)) = waiting else { return };
            let answered = computers::answer(waiting.id).await;
            this.update(cx, |this, cx| {
                this.waiting = None;
                match answered {
                    Ok(id) => this.open(id, cx),
                    Err(error) => this.problem = Some(error),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self._answer = None;
        if let Some(waiting) = self.waiting.take() {
            cx.background_executor().spawn(computers::cancel(waiting.id)).detach();
        }
        cx.notify();
    }

    /// One computer: its name over where it is, which opens or asks it.
    fn line(&self, id: &str, name: &str, place: String) -> gpui_kit::Stateful<Div> {
        let busy = self.busy.as_deref() == Some(id);
        div()
            .id(SharedString::from(format!("computer-{id}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(corner_px(10.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .px(px(14.))
            .py(reach(8., 12.))
            .cursor_pointer()
            .hover(|row| row.border_color(color::edge_strong()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(text_px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color::ink())
                            .cut(name.to_string()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(text_px(12.))
                            .text_color(color::ink_faint())
                            .cut(match busy {
                                true => t("drift.app.connecting").to_string(),
                                false => place,
                            }),
                    ),
            )
    }

    fn linked(&self, computer: &Computer, cx: &mut Context<Self>) -> AnyElement {
        let place: Vec<&str> = computer
            .address
            .as_deref()
            .into_iter()
            .chain(computer.anywhere.then(|| t("drift.app.anywhere")))
            .collect();
        let (open, forget) = (computer.id.clone(), computer.id.clone());
        let tone = match self.forgetting.as_ref() == Some(&computer.id) {
            true => Tone::Danger,
            false => Tone::Plain,
        };
        let button = control::button(
            SharedString::from(format!("forget-{}", computer.id)),
            t("drift.app.forget"),
            tone,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.forget(forget.clone(), cx);
        }));
        self.line(&computer.id, &computer.name, place.join(" \u{b7} "))
            .on_click(cx.listener(move |this, _, _, cx| this.open(open.clone(), cx)))
            .child(button)
            .into_any_element()
    }

    fn found(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let nearby = match &self.nearby {
            None => return vec![small(t("drift.connect.looking"), color::ink_muted())],
            Some(Err(error)) => return vec![small(error.clone(), color::danger())],
            Some(Ok(nearby)) => nearby.iter().filter(|computer| !computer.linked),
        };
        let lines: Vec<AnyElement> = nearby
            .map(|computer| {
                let address = computer.address.clone();
                self.line(&computer.address, &computer.name, computer.address.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.ask(address.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        match lines.is_empty() {
            true => vec![small(t("drift.connect.none"), color::ink_muted())],
            false => lines,
        }
    }

    fn connect(&self, cx: &mut Context<Self>) -> Div {
        let again = control::button("look-again", t("drift.connect.lookAgain"), Tone::Plain)
            .on_click(cx.listener(|this, _, _, cx| this.look(cx)));
        let typed = !self.address.read(cx).value().trim().is_empty();
        let connect = control::button("connect-typed", t("drift.connect.connect"), Tone::Primary)
            .when(!typed, |button| button.opacity(0.5))
            .on_click(cx.listener(|this, _, _, cx| this.ask_typed(cx)));
        let field = div()
            .flex_1()
            .min_w_0()
            .rounded(corner_px(6.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .py(reach(0., 4.))
            .text_size(text_px(14.))
            .child(Input::new(&self.address).appearance(false));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label("drift.connect.nearby"))
                    .child(again),
            )
            .children(self.found(cx))
            .child(div().mt(px(12.)).child(label("drift.connect.address")))
            .child(div().flex().items_center().gap(px(8.)).child(field).child(connect))
            .child(small(t("drift.computers.connectHint"), color::ink_faint()))
    }

    fn waits(waiting: &Waiting, cx: &mut Context<Self>) -> Div {
        let named = |key| t_with(key, &[("name", &waiting.name)]);
        let cancel = control::button("cancel-ask", t("common.cancel"), Tone::Plain)
            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .rounded(corner_px(10.))
            .border_1()
            .border_color(color::edge())
            .bg(color::surface())
            .p(px(20.))
            .text_size(text_px(14.))
            .child(div().text_color(color::ink()).child(named("drift.connect.waiting")))
            .child(
                div()
                    .text_size(text_px(32.))
                    .font_family(type_::code_font())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color::ink())
                    .child(waiting.code.clone()),
            )
            .child(small(named("drift.connect.compare"), color::ink_faint()))
            .child(cancel)
    }
}

fn label(key: &'static str) -> Div {
    div()
        .text_size(text_px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color::ink_faint())
        .child(t(key).to_uppercase())
}

fn small(text: impl Into<SharedString>, ink: gpui_kit::Hsla) -> AnyElement {
    div()
        .text_size(text_px(12.))
        .text_color(ink)
        .child(text.into())
        .into_any_element()
}

impl Render for Computers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        let problem = self.problem.clone().map(|problem| {
            div()
                .rounded(corner_px(8.))
                .border_1()
                .border_color(color::danger().opacity(0.4))
                .bg(color::danger().opacity(0.1))
                .px(px(12.))
                .py(px(8.))
                .child(small(problem, color::danger()))
        });
        let linked = self.listed.as_ref().map(|listed| {
            let lines: Vec<AnyElement> = listed
                .computers
                .iter()
                .map(|computer| self.linked(computer, cx))
                .collect();
            let none = lines
                .is_empty()
                .then(|| small(t("drift.app.empty"), color::ink_muted()));
            div().flex().flex_col().gap(px(8.)).children(lines).children(none)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(problem)
            .map(|page| match &self.waiting {
                Some(waiting) => page.child(Self::waits(waiting, cx)),
                None => page.children(linked).child(self.connect(cx)),
            })
    }
}
