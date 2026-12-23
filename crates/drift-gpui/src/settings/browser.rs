//! Browser: the `browser` tool and how its browsers start, where each browser's program is, and the open
//! workspace's own setup with its stored sign-ins.

use std::rc::Rc;
use std::time::Duration;

use drift_engine::api::browser::{CredentialInput, WorkspaceBrowser};
use drift_engine::api::settings::EngineSettings;
use drift_engine::browser::engines::EngineStatus;
use drift_engine::browser::project::Credential;
use drift_engine::browser::{BrowserProject, BrowserSettings, Kind, Storage, Window as Shown};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use super::fields::{self, Look};
use super::panel::{self, Head};
use super::rows::{self, Dropdown};
use super::{Section, Settings, tools};
use crate::app::Shell;
use crate::browser::engine_label;
use crate::design::{color, control, px, text_px};
use crate::i18n::{t, t_with};

const KINDS: [Kind; 5] = [Kind::Chrome, Kind::Edge, Kind::Firefox, Kind::Camoufox, Kind::Ie];
/// How often a running download is asked how far it is.
const DOWNLOAD_POLL: Duration = Duration::from_secs(1);
const SIGN_INS: &str = "browser-sign-ins";

#[derive(Default)]
pub struct Browser {
    engines: Vec<EngineStatus>,
    /// The browser whose program's path is being typed.
    placing: Option<Kind>,
    workspace: Option<WorkspaceBrowser>,
}

fn downloading(status: &EngineStatus) -> bool {
    status
        .download
        .as_ref()
        .is_some_and(|download| download.error.is_none())
}

fn take_engines(settings: &mut Settings, engines: Vec<EngineStatus>) {
    settings.browser.engines = engines;
}

fn take_credentials(settings: &mut Settings, credentials: Vec<Credential>) {
    if let Some(workspace) = &mut settings.browser.workspace {
        workspace.credentials = credentials;
    }
}

impl Shell {
    /// Reads each browser's state, and again every second while one downloads and the section is open.
    pub fn read_browser_engines(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let read = client.browser_engines().await;
                let more = this.update(cx, |this, cx| {
                    let settings = this.settings()?;
                    match read {
                        Ok(engines) => settings.browser.engines = engines,
                        Err(error) => settings.error = Some(error.to_string()),
                    }
                    cx.notify();
                    let watching = settings.section == Section::Browser && settings.error.is_none();
                    (watching && settings.browser.engines.iter().any(downloading)).then_some(())
                });
                if !matches!(more, Ok(Some(()))) {
                    return;
                }
                cx.background_executor().timer(DOWNLOAD_POLL).await;
            }
        })
        .detach();
    }

    pub fn read_workspace_browser(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.selected_workspace.clone() else {
            return;
        };
        let client = self.client.clone();
        self.ask(
            async move { client.workspace_browser(&workspace).await },
            |settings, workspace| settings.browser.workspace = Some(workspace),
            cx,
        );
    }

    fn download_browser(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let started = client.download_browser(kind).await;
            this.update(cx, |this, cx| match started {
                Ok(()) => this.read_browser_engines(cx),
                Err(error) => this.settings_error(error.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    fn place_browser(&mut self, kind: Kind, path: Option<String>, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            settings.browser.placing = None;
        }
        let client = self.client.clone();
        self.ask(
            async move { client.set_browser_path(kind, path).await },
            take_engines,
            cx,
        );
    }

    fn save_sign_in(&mut self, name: String, input: CredentialInput, cx: &mut Context<Self>) {
        let Some(workspace) = self.selected_workspace.clone() else {
            return;
        };
        let client = self.client.clone();
        self.ask(
            async move { client.save_browser_credential((&workspace, &name), &input).await },
            take_credentials,
            cx,
        );
    }

    fn remove_sign_in(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.selected_workspace.clone() else {
            return;
        };
        let client = self.client.clone();
        self.ask(
            async move { client.remove_browser_credential(&workspace, &name).await },
            take_credentials,
            cx,
        );
    }
}

fn save(shell: &mut Shell, browser: BrowserSettings, cx: &mut Context<Shell>) {
    let change = EngineSettings {
        browser: Some(browser),
        ..Default::default()
    };
    shell.change_engine(change, cx);
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let chosen = settings.engine.as_ref().and_then(|engine| engine.browser.as_ref());
    let engines: Vec<AnyElement> = settings
        .browser
        .engines
        .iter()
        .flat_map(|status| engine_rows(status, settings.browser.placing, window, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .children(chosen.map(|chosen| tool_group(chosen, cx)))
        .child(rows::group(t("drift.settings.browser.engines"), engines))
        .child(workspace_group(shell, settings, window, cx))
        .into_any_element()
}

/// The `browser` tool and how its browsers start.
fn tool_group(chosen: &BrowserSettings, cx: &mut Context<Shell>) -> AnyElement {
    let flipped = BrowserSettings {
        enabled: !chosen.enabled,
        ..chosen.clone()
    };
    let enabled = rows::switch(
        "browser-tool",
        (
            t("drift.settings.browser.enabled.title").into(),
            t("drift.settings.browser.enabled.description").into(),
        ),
        Some(chosen.enabled),
        Rc::new(move |shell, cx| save(shell, flipped.clone(), cx)),
        cx,
    );
    let mut pick = |id: &'static str,
                    copy: (&'static str, &'static str),
                    (options, now): (Vec<(SharedString, SharedString)>, usize),
                    set: fn(&mut BrowserSettings, usize)| {
        let kept = chosen.clone();
        let pick = Rc::new(move |shell: &mut Shell, key: &str, cx: &mut Context<Shell>| {
            let mut next = kept.clone();
            set(&mut next, key.parse().unwrap_or_default());
            save(shell, next, cx);
        });
        let dropdown = Dropdown::one(options, now.to_string());
        rows::row(id, t(copy.0), t(copy.1))
            .when(!chosen.enabled, |row| row.opacity(0.5))
            .child(rows::dropdown(&format!("{id}-picker"), dropdown, pick, cx))
            .into_any_element()
    };
    let numbered = |labels: &[&'static str]| -> Vec<(SharedString, SharedString)> {
        labels
            .iter()
            .enumerate()
            .map(|(at, label)| (at.to_string().into(), (*label).into()))
            .collect()
    };
    let engine = pick(
        "browser-engine",
        (
            "drift.settings.browser.engine.title",
            "drift.settings.browser.engine.description",
        ),
        (
            numbered(&KINDS.map(engine_label)),
            KINDS.iter().position(|kind| *kind == chosen.engine).unwrap_or_default(),
        ),
        |next, at| next.engine = KINDS[at],
    );
    let storage = pick(
        "browser-storage",
        (
            "drift.settings.browser.storage.title",
            "drift.settings.browser.storage.description",
        ),
        (
            numbered(&[
                t("drift.settings.browser.storage.isolated"),
                t("drift.settings.browser.storage.shared"),
            ]),
            (chosen.storage == Storage::Shared) as usize,
        ),
        |next, at| next.storage = if at == 1 { Storage::Shared } else { Storage::Isolated },
    );
    let shown = pick(
        "browser-window",
        (
            "drift.settings.browser.window.title",
            "drift.settings.browser.window.description",
        ),
        (
            numbered(&[
                t("drift.settings.browser.window.hidden"),
                t("drift.settings.browser.window.offscreen"),
            ]),
            (chosen.window == Shown::Offscreen) as usize,
        ),
        |next, at| next.window = if at == 1 { Shown::Offscreen } else { Shown::Hidden },
    );
    rows::group(t("drift.settings.browser.tool"), [enabled, engine, storage, shown])
}

fn engine_note(status: &EngineStatus) -> String {
    if let Some(download) = &status.download {
        if let Some(error) = &download.error {
            return t_with("drift.settings.browser.downloadFailed", &[("error", error)]);
        }
        let percent = (download.done * 100).checked_div(download.total).unwrap_or_default();
        return t_with(
            "drift.settings.browser.downloading",
            &[("percent", &percent.to_string())],
        );
    }
    match status.available {
        true => status.path.clone(),
        false => status.missing.clone(),
    }
    .unwrap_or_else(|| {
        t(match status.available {
            true => "drift.settings.browser.ready",
            false => "drift.settings.browser.unavailable",
        })
        .into()
    })
}

fn path_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Ie => t("drift.settings.browser.driverPath"),
        _ => t("drift.settings.browser.path"),
    }
}

/// A browser, whether it can run here, and the box its path is typed into while that is open.
fn engine_rows(
    status: &EngineStatus,
    placing: Option<Kind>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let kind = status.engine;
    let label = engine_label(kind);
    let state = match status.available {
        true => ("drift.settings.browser.ready", color::ok()),
        false => ("drift.settings.browser.missing", color::ink_faint()),
    };
    let download = (status.downloadable && !status.available).then(|| {
        let button = rows::button(
            format!("browser-download-{label}"),
            t("drift.settings.browser.download"),
        );
        match downloading(status) {
            true => control::disabled(button),
            false => button.on_click(cx.listener(move |shell, _, _, cx| shell.download_browser(kind, cx))),
        }
    });
    let place = rows::button(format!("browser-place-{label}"), path_label(kind)).on_click(cx.listener(
        move |shell, _, _, cx| {
            if let Some(settings) = shell.settings() {
                let placing = &mut settings.browser.placing;
                *placing = (*placing != Some(kind)).then_some(kind);
            }
            cx.notify();
        },
    ));
    let row = rows::row(format!("browser-{label}"), label, engine_note(status))
        .child(div().text_size(text_px(12.)).text_color(state.1).child(t(state.0)))
        .children(download)
        .child(place)
        .into_any_element();
    let form = (placing == Some(kind)).then(|| path_form(status, window, cx));
    [row].into_iter().chain(form).collect()
}

fn path_form(status: &EngineStatus, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let kind = status.engine;
    let given = status.path.clone().filter(|_| status.custom).unwrap_or_default();
    let look = Look {
        placeholder: t("drift.settings.browser.pathPlaceholder").into(),
        code: true,
        start: given.into(),
        ..Look::default()
    };
    let input = fields::draft(format!("browser-path-{}", engine_label(kind)), &look, window, cx);
    let field = fields::boxed(&input, &look);
    let submit: fields::Submit = Rc::new(move |shell, _, cx| {
        let path = fields::text(&input, cx);
        shell.place_browser(kind, (!path.is_empty()).then_some(path), cx);
    });
    let save = tools::submit_button("browser-path-save", "common.save", true, &submit, cx);
    let find = status.custom.then(|| {
        rows::button("browser-path-find", t("drift.settings.browser.findItself"))
            .on_click(cx.listener(move |shell, _, _, cx| shell.place_browser(kind, None, cx)))
            .into_any_element()
    });
    let form = fields::form([field, save].into_iter().chain(find), submit, cx);
    div()
        .px(px(4.))
        .py(px(10.))
        .border_b_1()
        .border_color(color::edge().opacity(0.7))
        .child(form)
        .into_any_element()
}

fn plain(text: &'static str) -> AnyElement {
    div()
        .px(px(4.))
        .py(px(12.))
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(text)
        .into_any_element()
}

/// The open workspace's drift.json `browser` section as read, and the sign-ins stored for it.
fn workspace_group(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let Some(name) = shell.selected_workspace_name() else {
        return rows::group(
            t("drift.settings.browser.workspace"),
            [plain(t("drift.settings.browser.noWorkspace"))],
        );
    };
    let reload = rows::button("browser-reload", t("drift.settings.browser.reload"))
        .on_click(cx.listener(|shell, _, _, cx| shell.read_workspace_browser(cx)))
        .into_any_element();
    let mut lines = Vec::new();
    if let Some(workspace) = &settings.browser.workspace {
        lines = project_rows(&workspace.project);
        if lines.is_empty() {
            lines.push(plain(t("drift.settings.browser.noProject")));
        }
        let open = settings.unfolded.contains(SIGN_INS);
        lines.push(sign_ins(&workspace.credentials, open, window, cx));
    }
    let title = t_with("drift.settings.browser.workspaceNamed", &[("name", &name)]);
    rows::group_with(title, Some(reload), lines)
}

/// What the project's drift.json sets, one row each; the file itself is where it is changed.
fn project_rows(project: &BrowserProject) -> Vec<AnyElement> {
    let patterns: Vec<String> = project
        .engines
        .iter()
        .map(|(kind, patterns)| format!("{}: {}", engine_label(*kind), patterns.join(", ")))
        .collect();
    let login = project.login.as_ref().map(|login| {
        t_with(
            "drift.settings.browser.project.loginWith",
            &[("name", &login.credential)],
        )
    });
    [
        (
            "drift.settings.browser.project.engine",
            project.engine.map(|kind| engine_label(kind).to_string()),
        ),
        ("drift.settings.browser.project.baseUrl", project.base_url.clone()),
        (
            "drift.settings.browser.project.patterns",
            (!patterns.is_empty()).then(|| patterns.join("; ")),
        ),
        ("drift.settings.browser.project.login", login),
        ("drift.settings.browser.project.notes", project.notes.clone()),
    ]
    .into_iter()
    .filter_map(|(title, value)| Some(rows::row(title, t(title), value?).into_any_element()))
    .collect()
}

/// A sign-in's user, domain and whether its password is stored.
fn sign_in_detail(credential: &Credential) -> String {
    let password = match credential.has_password {
        true => "drift.settings.browser.passwordStored",
        false => "drift.settings.browser.noPassword",
    };
    [credential.user.as_str(), credential.domain.as_str(), t(password)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

type Boxes = [gpui_kit::Entity<gpui_kit::component::input::InputState>; 4];

/// The sign-ins stored for the workspace: names and users here, passwords only in the keychain.
fn sign_ins(credentials: &[Credential], open: bool, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let names: Vec<&str> = credentials.iter().map(|credential| credential.name.as_str()).collect();
    let head = Head {
        id: SIGN_INS.into(),
        title: t("drift.settings.browser.credentials").into(),
        description: match names.is_empty() {
            true => t("drift.settings.browser.noCredentials").into(),
            false => names.join(" \u{b7} ").into(),
        },
        actions: Vec::new(),
        open: Some(open),
    };
    let body = open.then(|| {
        let (boxes, form) = sign_in_form(window, cx);
        let lines: Vec<AnyElement> = credentials
            .iter()
            .map(|credential| sign_in_line(credential, &boxes, cx))
            .collect();
        div()
            .children(lines)
            .child(panel::foot(form))
            .child(panel::note(t("drift.settings.browser.credentialsHint")))
            .into_any_element()
    });
    panel::disclosure(head, body, cx)
}

/// One sign-in; clicking it puts it in the form to be changed.
fn sign_in_line(credential: &Credential, boxes: &Boxes, cx: &mut Context<Shell>) -> AnyElement {
    let name = credential.name.clone();
    let named = [("name", name.as_str())];
    let edit = div()
        .id(SharedString::from(format!("sign-in-{name}")))
        .flex()
        .flex_1()
        .min_w_0()
        .items_baseline()
        .gap(px(8.))
        .cursor_pointer()
        .child(
            div()
                .flex_shrink_0()
                .text_color(color::ink())
                .child(credential.name.clone()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(color::ink_faint())
                .child(sign_in_detail(credential)),
        );
    let edit = control::hinted(edit, t_with("drift.settings.browser.editCredential", &named)).on_click({
        let (credential, boxes) = (credential.clone(), boxes.clone());
        cx.listener(move |_, _, window, cx| {
            let values = [&credential.name, &credential.user, "", &credential.domain];
            for (input, value) in boxes.iter().zip(values) {
                fields::fill(input, value, window, cx);
            }
        })
    });
    let says = t_with("drift.settings.browser.removeCredential", &named);
    let remove = panel::line_button(format!("sign-in-remove-{name}"), "icons/trash.svg", says)
        .on_click(cx.listener(move |shell, _, _, cx| shell.remove_sign_in(name.clone(), cx)));
    panel::line().child(edit).child(remove).into_any_element()
}

/// The name, user, password and domain boxes, and the form they sit in.
fn sign_in_form(window: &mut Window, cx: &mut Context<Shell>) -> (Boxes, AnyElement) {
    let look = |placeholder: &'static str, width: Option<f32>, masked: bool| Look {
        placeholder: t(placeholder).into(),
        width,
        masked,
        ..Look::default()
    };
    let looks = [
        look("drift.settings.browser.credentialName", Some(112.), false),
        look("drift.settings.browser.user", None, false),
        look("drift.settings.browser.password", None, true),
        look("drift.settings.browser.domain", Some(96.), false),
    ];
    let boxes: Boxes = std::array::from_fn(|at| fields::draft(format!("sign-in-box-{at}"), &looks[at], window, cx));
    let ready = !fields::text(&boxes[0], cx).is_empty() && !fields::text(&boxes[1], cx).is_empty();
    let submit: fields::Submit = Rc::new({
        let boxes = boxes.clone();
        move |shell, window, cx| {
            let [name, user, _, domain] = boxes.each_ref().map(|input| fields::text(input, cx));
            // A password keeps the spaces it was typed with; left empty, the stored one stays.
            let password = boxes[2].read(cx).value().to_string();
            if name.is_empty() || user.is_empty() {
                return;
            }
            let input = CredentialInput {
                user,
                domain,
                password: (!password.is_empty()).then_some(password),
            };
            shell.save_sign_in(name, input, cx);
            for input in &boxes {
                fields::clear(input, window, cx);
            }
        }
    });
    let save = tools::submit_button("sign-in-save", "common.save", ready, &submit, cx);
    let shown = boxes.iter().zip(&looks).map(|(input, look)| fields::boxed(input, look));
    let form = fields::form(shown.chain([save]).collect::<Vec<_>>(), submit, cx);
    (boxes, form)
}

#[cfg(test)]
mod tests {
    use drift_engine::browser::engines::Download;

    use super::*;

    #[test]
    fn a_download_shows_how_far_it_is_or_why_it_failed() {
        let mut status = EngineStatus {
            engine: Kind::Camoufox,
            available: false,
            path: None,
            custom: false,
            missing: Some("Camoufox is not downloaded".into()),
            downloadable: true,
            download: None,
        };
        assert_eq!(engine_note(&status), "Camoufox is not downloaded");
        status.download = Some(Download {
            done: 5,
            total: 0,
            error: None,
        });
        assert!(downloading(&status));
        assert_eq!(engine_note(&status), "Downloading... 0%");
        status.download = Some(Download {
            done: 1,
            total: 4,
            error: Some("no network".into()),
        });
        assert!(!downloading(&status));
        assert_eq!(engine_note(&status), "The download failed: no network");
    }
}
