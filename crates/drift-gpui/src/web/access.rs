//! Which computer this device uses, in place of the page that lets devices in: that one is on the computer itself.

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};
use wasm_bindgen_futures::spawn_local;

use super::{Settings, rows};
use crate::app::Shell;
use crate::design::px;
use crate::engine::Method;
use crate::host::transport::{fetch, go, in_app, sign_in};
use crate::i18n::t;

#[derive(Default)]
pub struct Remote;

impl Shell {
    #[expect(clippy::unused_self, reason = "a desktop reads its devices here")]
    pub fn read_remote(&mut self, _: &mut Context<Self>) {}
}

fn sign_out() {
    spawn_local(async {
        fetch(&Method::POST, "/auth/logout", None).await.ok();
        go(sign_in());
    });
}

pub fn render(shell: &Shell, _: &Settings, _: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let switch = in_app()
        .then(|| rows::button("remote-switch", t("drift.remote.device.switch")).on_click(|_, _, _| go(sign_in())));
    let leave = rows::button("remote-sign-out", t("drift.remote.device.signOut")).on_click(|_, _, _| sign_out());
    let line = rows::row(
        "remote-device",
        t("drift.remote.connected"),
        t("drift.remote.manageOnDesktop"),
    )
    .child(div().flex().gap(px(8.)).children(switch).child(leave));
    let lines = [line.into_any_element()]
        .into_iter()
        .chain(crate::host::lock_row(shell, cx));
    rows::group(t("drift.remote.title"), lines).into_any_element()
}
