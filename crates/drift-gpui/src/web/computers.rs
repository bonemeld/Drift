//! The phone app's computers, which its own server on the phone keeps, and the page that lists them.

use drift_types::remote::{Listed, Nearby, Waiting};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, WindowOptions, div,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::transport::{call, go};
use crate::computers::{Computers, Said};
use crate::design::{color, px, text_px, type_};
use crate::engine::{Method, Pending};
use crate::i18n::t;

#[derive(Serialize)]
struct Id {
    id: String,
}

fn post<T: DeserializeOwned + Send + 'static>(path: &'static str, body: &impl Serialize) -> Pending<Result<T, String>> {
    call(Method::POST, path, serde_json::to_vec(body).ok())
}

/// An answer that only says it worked.
fn done(answer: Pending<Result<serde_json::Value, String>>) -> Pending<Result<(), String>> {
    Box::pin(async move { answer.await.map(|_| ()) })
}

pub fn list() -> Pending<Result<Listed, String>> {
    call(Method::GET, "/computers", None)
}

pub fn nearby() -> Pending<Result<Vec<Nearby>, String>> {
    #[derive(Deserialize)]
    struct Found {
        nearby: Vec<Nearby>,
    }
    let found = call::<Found>(Method::GET, "/nearby", None);
    Box::pin(async move { found.await.map(|found| found.nearby) })
}

pub fn ask(address: String) -> Pending<Result<Waiting, String>> {
    #[derive(Serialize)]
    struct To {
        address: String,
    }
    post("/ask", &To { address })
}

/// Waits for the computer's user, giving the id it is linked by.
pub fn answer(id: String) -> Pending<Result<String, String>> {
    #[derive(Deserialize)]
    struct Linked {
        id: String,
    }
    let linked = post::<Linked>("/answer", &Id { id });
    Box::pin(async move { linked.await.map(|linked| linked.id) })
}

pub fn cancel(id: String) -> Pending<Result<(), String>> {
    done(post("/cancel", &Id { id }))
}

/// Reaches a computer, which the app drives from then on.
pub fn choose(id: String) -> Pending<Result<(), String>> {
    done(post("/use", &Id { id }))
}

pub fn forget(id: String) -> Pending<Result<(), String>> {
    done(post("/forget", &Id { id }))
}

/// The app's first screen until a computer is chosen, and where Switch computer leads.
struct Page {
    computers: Entity<Computers>,
    _chosen: Subscription,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let edges = crate::phone::edges(window);
        div()
            .id("computers")
            .size_full()
            .overflow_y_scroll()
            .bg(color::bg())
            .text_color(color::ink())
            .font_family(type_::ui_font())
            .pt(edges.top + px(24.))
            .pb(edges.bottom + px(24.))
            .px(px(16.))
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(512.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(
                        div()
                            .text_size(text_px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("drift.app.title")),
                    )
                    .child(self.computers.clone()),
            )
    }
}

/// Shows the page, saying why a computer could not be reached when it was come back from.
pub fn open(problem: Option<String>) {
    super::application().with_assets(crate::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        super::prepare(cx);
        crate::app::dress(&crate::prefs::Prefs::load("/".as_ref(), None), "", cx);
        let opened = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            super::quiet(window);
            cx.new(|cx| {
                let computers = cx.new(|cx| Computers::new(problem, window, cx));
                let chosen = cx.subscribe(&computers, |_, _, said: &Said, _| {
                    if matches!(said, Said::Chosen(_)) {
                        go("/app");
                    }
                });
                Page {
                    computers,
                    _chosen: chosen,
                }
            })
        });
        cx.spawn(async move |_| opened.await.expect("the window opens"))
            .detach();
        super::surround(crate::design::color::bg());
    });
}
