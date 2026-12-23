//! The page a server is added or changed on.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::form::{Form, Kind, List, Pair};
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{color, px, text_px};
use crate::i18n::t;
use crate::settings::fields::{self, Look};
use crate::settings::{panel, rows};

/// What typing in a box changes.
type Set = Rc<dyn Fn(&mut Form, String)>;

impl Shell {
    fn edit_mcp(&mut self, edit: impl FnOnce(&mut Form), cx: &mut Context<Self>) {
        if let Some(form) = self.settings().and_then(|settings| settings.mcp.form.as_mut()) {
            edit(form);
        }
        cx.notify();
    }

    /// Shows an entry's value or hides it; a saved one is fetched the first time.
    fn show_mcp_value(&mut self, list: List, id: u64, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(form) = self.settings().and_then(|settings| settings.mcp.form.as_mut()) else {
            return;
        };
        let server = form.original.clone();
        let Some(pair) = form.pair(list, id) else { return };
        let fetched = !pair.shown && pair.saved && pair.value.is_empty();
        let Some(server) = server.filter(|_| fetched) else {
            pair.shown = !pair.shown;
            return cx.notify();
        };
        let key = pair.key.clone();
        self.ask(
            async move { client.mcp_saved_value(&server, &key).await },
            move |settings, saved| {
                let pair = settings.mcp.form.as_mut().and_then(|form| form.pair(list, id));
                if let Some(pair) = pair {
                    pair.value = saved.value;
                    pair.shown = true;
                }
            },
            cx,
        );
    }
}

fn typed(
    id: String,
    (given, look): (&str, Look),
    set: Set,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look { live: true, ..look };
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.edit_mcp(|form| set(form, text), cx));
    fields::saved(id, (given, look), save, window, cx)
}

fn code(placeholder: &str) -> Look {
    Look {
        code: true,
        placeholder: placeholder.to_string().into(),
        ..Look::default()
    }
}

/// A label over what it names; a required one has a star.
fn labelled(label: &'static str, required: bool, child: AnyElement) -> AnyElement {
    let star = required.then(|| div().text_color(color::ink_faint()).child("*"));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .gap(px(4.))
                .text_size(text_px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(t(label))
                .children(star),
        )
        .child(child)
        .into_any_element()
}

/// A box on a line of its own.
fn line(children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .children(children)
        .into_any_element()
}

fn choice(
    id: &'static str,
    options: [(&'static str, &'static str); 2],
    now: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let options = options.map(|(key, label)| (key.into(), t(label).into())).to_vec();
    let picked = rows::segmented(
        id,
        options,
        now,
        Rc::new(|shell, key, cx| {
            let kind = match key {
                "local" => Kind::Stdio,
                "sse" => Kind::Sse,
                _ => Kind::Http,
            };
            shell.edit_mcp(
                |form| {
                    // "Remote" keeps whichever remote transport was chosen.
                    if key != "remote" || form.kind == Kind::Stdio {
                        form.kind = kind;
                    }
                },
                cx,
            );
        }),
        cx,
    );
    div().flex().child(picked).into_any_element()
}

pub fn render(form: &Form, busy: bool, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let title = match form.original {
        Some(_) => "drift.mcp.edit",
        None => "drift.mcp.add",
    };
    let name = typed(
        "mcp-name".into(),
        (&form.name, code("")),
        Rc::new(|form, text| form.name = text),
        window,
        cx,
    );
    let place = choice(
        "mcp-place",
        [("local", "drift.mcp.form.local"), ("remote", "drift.mcp.form.remote")],
        if form.kind == Kind::Stdio { "local" } else { "remote" },
        cx,
    );
    let mut parts = vec![
        div()
            .text_size(text_px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(t(title))
            .into_any_element(),
        labelled("drift.mcp.name", true, line([name])),
        labelled("drift.mcp.form.type", true, place),
    ];
    match form.kind {
        Kind::Stdio => parts.extend(local(form, window, cx)),
        Kind::Http | Kind::Sse => parts.extend(remote(form, window, cx)),
    }
    let timeout = typed(
        "mcp-timeout".into(),
        (&form.timeout, code(t("drift.mcp.form.timeoutNone"))),
        Rc::new(|form, text| form.timeout = text),
        window,
        cx,
    );
    parts.push(labelled("drift.mcp.form.timeout", false, line([timeout])));
    let trusted = control::toggle("mcp-trusted", form.trusted)
        .on_click(cx.listener(|shell, _, _, cx| shell.edit_mcp(|form| form.trusted = !form.trusted, cx)));
    parts.push(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(text_px(12.5))
            .child(trusted)
            .child(t("drift.mcp.readOnlyTrusted"))
            .into_any_element(),
    );
    parts.extend(form.error.clone().map(|error| {
        div()
            .text_size(text_px(12.))
            .text_color(color::danger())
            .child(error)
            .into_any_element()
    }));
    parts.push(buttons(busy, cx));
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .max_w(px(704.))
        .children(parts)
        .into_any_element()
}

fn buttons(busy: bool, cx: &mut Context<Shell>) -> AnyElement {
    let cancel = rows::button("mcp-cancel", t("common.cancel"))
        .on_click(cx.listener(|shell, _, _, cx| shell.close_mcp_editor(cx)));
    let label = if busy { "common.loading" } else { "common.save" };
    let save = control::button("mcp-save", t(label), Tone::Solid).py(px(4.));
    let save = match busy {
        true => control::disabled(save),
        false => save.on_click(cx.listener(|shell, _, _, cx| shell.save_mcp(cx))),
    };
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(cancel)
        .child(save)
        .into_any_element()
}

/// The command with its arguments, environment and folder.
fn local(form: &Form, window: &mut Window, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    let mut words: Vec<AnyElement> = form
        .command
        .iter()
        .enumerate()
        .map(|(at, word)| {
            let id = word.id;
            let set: Set = Rc::new(move |form, text| {
                if let Some(word) = form.command.iter_mut().find(|word| word.id == id) {
                    word.text = text;
                }
            });
            let look = code(if at == 0 { "npx" } else { "--argument" });
            let field = typed(format!("mcp-word-{id}"), (&word.text, look), set, window, cx);
            let remove = (at > 0).then(|| {
                let says = t("drift.mcp.form.removeArgument");
                panel::icon_button(format!("mcp-word-remove-{id}"), "icons/x.svg", says)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.edit_mcp(|form| form.command.retain(|word| word.id != id), cx);
                    }))
                    .into_any_element()
            });
            line([field].into_iter().chain(remove))
        })
        .collect();
    let add = rows::button("mcp-word-add", t("drift.mcp.form.addArgument"))
        .on_click(cx.listener(|shell, _, _, cx| shell.edit_mcp(|form| form.add_word(String::new()), cx)));
    words.push(line([add.into_any_element()]));
    let cwd = typed(
        "mcp-cwd".into(),
        (&form.cwd, code(t("drift.mcp.form.cwdDefault"))),
        Rc::new(|form, text| form.cwd = text),
        window,
        cx,
    );
    [
        labelled("drift.mcp.form.command", true, stacked(words)),
        labelled(
            "drift.mcp.form.environment",
            false,
            pairs(List::Environment, &form.environment, window, cx),
        ),
        labelled("drift.mcp.form.cwd", false, line([cwd])),
    ]
}

fn stacked(lines: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().gap(px(8.)).children(lines).into_any_element()
}

/// The address with its headers and sign-in app.
fn remote(form: &Form, window: &mut Window, cx: &mut Context<Shell>) -> [AnyElement; 4] {
    let transport = choice(
        "mcp-transport",
        [
            ("http", "drift.mcp.transport.streamable_http"),
            ("sse", "drift.mcp.transport.sse"),
        ],
        if form.kind == Kind::Sse { "sse" } else { "http" },
        cx,
    );
    let url = typed(
        "mcp-url".into(),
        (&form.url, code("https://example.com/mcp")),
        Rc::new(|form, text| form.url = text),
        window,
        cx,
    );
    [
        labelled("drift.mcp.form.transport", true, transport),
        labelled("drift.mcp.form.url", true, line([url])),
        labelled(
            "drift.mcp.form.headers",
            false,
            pairs(List::Headers, &form.headers, window, cx),
        ),
        app(form, window, cx),
    ]
}

/// An app registered by hand, for a server that will not register Drift.
fn app(form: &Form, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let id = typed(
        "mcp-client-id".into(),
        (&form.client_id, code("")),
        Rc::new(Form::set_client_id),
        window,
        cx,
    );
    let kept = match form.secret_saved {
        true => "drift.mcp.form.savedValue",
        false => "drift.mcp.form.clientSecretNone",
    };
    let secret = typed(
        format!("mcp-client-secret-{}", form.secret_saved),
        (
            &form.client_secret,
            Look {
                masked: true,
                ..code(t(kept))
            },
        ),
        Rc::new(|form, text| form.client_secret = text),
        window,
        cx,
    );
    let scopes = typed(
        "mcp-scopes".into(),
        (&form.scopes, code(t("drift.mcp.form.scopesNone"))),
        Rc::new(|form, text| form.scopes = text),
        window,
        cx,
    );
    let hint = div()
        .text_size(text_px(11.5))
        .text_color(color::ink_faint())
        .child(t("drift.mcp.form.appHint"));
    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .rounded(crate::design::corner_px(6.))
        .border_1()
        .border_color(color::edge_strong())
        .p(px(12.))
        .child(hint)
        .child(labelled("drift.mcp.form.clientId", false, line([id])))
        .child(labelled("drift.mcp.form.clientSecret", false, line([secret])))
        .child(labelled("drift.mcp.form.scopes", false, line([scopes])));
    labelled("drift.mcp.form.app", false, body.into_any_element())
}

fn pairs(list: List, pairs: &[Pair], window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let mut lines: Vec<AnyElement> = pairs.iter().map(|pair| pair_line(list, pair, window, cx)).collect();
    let id = match list {
        List::Environment => "mcp-environment-add",
        List::Headers => "mcp-headers-add",
    };
    let add = rows::button(id, t("drift.mcp.form.addPair"))
        .on_click(cx.listener(move |shell, _, _, cx| shell.edit_mcp(|form| form.add_pair(list, ""), cx)));
    lines.push(line([add.into_any_element()]));
    stacked(lines)
}

/// A name and its value. Values are often keys, so they are masked, and a saved one is fetched only by its eye.
fn pair_line(list: List, pair: &Pair, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (id, shown) = (pair.id, pair.shown);
    let key = typed(
        format!("mcp-key-{id}"),
        (&pair.key, code("NAME")),
        Rc::new(move |form, text| form.name_pair(list, id, text)),
        window,
        cx,
    );
    let look = Look {
        masked: !shown,
        ..code(if pair.saved { t("drift.mcp.form.savedValue") } else { "" })
    };
    // A box keeps the mask it was made with, so showing the value makes another.
    let value = typed(
        format!("mcp-value-{id}-{shown}-{}", pair.saved),
        (&pair.value, look),
        Rc::new(move |form, text| {
            if let Some(pair) = form.pair(list, id) {
                pair.value = text;
            }
        }),
        window,
        cx,
    );
    let (icon, says) = match shown {
        true => ("icons/eye-off.svg", "drift.mcp.form.hideValue"),
        false => ("icons/eye.svg", "drift.mcp.form.showValue"),
    };
    let eye = panel::icon_button(format!("mcp-show-{id}"), icon, t(says))
        .on_click(cx.listener(move |shell, _, _, cx| shell.show_mcp_value(list, id, cx)));
    let remove = panel::icon_button(
        format!("mcp-pair-remove-{id}"),
        "icons/x.svg",
        t("drift.mcp.form.removePair"),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.edit_mcp(|form| form.pairs(list).retain(|pair| pair.id != id), cx);
    }));
    line([key, value, eye.into_any_element(), remove.into_any_element()])
}
