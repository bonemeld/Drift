//! The user's own registries: the list of them, and the page one is added or changed on.

use std::rc::Rc;

use drift_types::config::registry::{RegistryKind, RegistrySource, SourceInput, SourceKind};
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::back;
use crate::app::Shell;
use crate::design::control::{self, Tone};
use crate::design::{Cut as _, color, px, text_px, type_};
use crate::i18n::t;
use crate::settings::fields::{self, Look};
use crate::settings::panel::{self, Item};
use crate::settings::rows::{self, Dropdown};
use crate::settings::{Section, Settings};

#[derive(Default)]
pub struct Sources {
    draft: Option<Draft>,
    busy: bool,
}

impl Sources {
    pub fn editing(&self) -> bool {
        self.draft.is_some()
    }
}

/// A source as typed; `token` is none until one is typed, which keeps the saved one.
#[derive(Clone)]
struct Draft {
    source: RegistrySource,
    token: Option<String>,
}

const KINDS: [(SourceKind, &str); 4] = [
    (SourceKind::Url, "url"),
    (SourceKind::Github, "github"),
    (SourceKind::AzureDevops, "azure_devops"),
    (SourceKind::Folder, "folder"),
];

fn kind_key(kind: SourceKind) -> &'static str {
    KINDS
        .iter()
        .find(|(known, _)| *known == kind)
        .map_or("url", |(_, key)| key)
}

/// What each kind's strings are: its name, hint, the location's label, an example of one, and the token's label.
struct Words {
    name: &'static str,
    hint: &'static str,
    location: &'static str,
    example: &'static str,
    token: Option<&'static str>,
}

fn words(kind: SourceKind) -> Words {
    match kind {
        SourceKind::Url => Words {
            name: "drift.registry.sources.kind.url",
            hint: "drift.registry.sources.kindHint.url",
            location: "drift.registry.sources.location.url",
            example: "https://registry.example.com/plugins.json",
            token: Some("drift.registry.sources.token.url"),
        },
        SourceKind::Github => Words {
            name: "drift.registry.sources.kind.github",
            hint: "drift.registry.sources.kindHint.github",
            location: "drift.registry.sources.location.github",
            example: "https://github.com/acme/drift-plugins",
            token: Some("drift.registry.sources.token.github"),
        },
        SourceKind::AzureDevops => Words {
            name: "drift.registry.sources.kind.azure_devops",
            hint: "drift.registry.sources.kindHint.azure_devops",
            location: "drift.registry.sources.location.azure_devops",
            example: "https://dev.azure.com/acme/Tools/_git/drift-plugins",
            token: Some("drift.registry.sources.token.azure_devops"),
        },
        SourceKind::Folder => Words {
            name: "drift.registry.sources.kind.folder",
            hint: "drift.registry.sources.kindHint.folder",
            location: "drift.registry.sources.location.folder",
            example: "\\\\fileserver\\drift\\registry",
            token: None,
        },
    }
}

/// What is wrong with a location, once there is one.
fn problem(source: &RegistrySource) -> Option<&'static str> {
    let url = source.url.trim();
    if url.is_empty() {
        return None;
    }
    let github = || drift_types::config::registry::github_repo(url).is_some();
    let azure = || drift_types::config::registry::azure_repo(url).is_some();
    match source.source {
        SourceKind::Url if url.starts_with("http://") && !source.allow_http => {
            Some("drift.registry.sources.problem.http")
        }
        SourceKind::Url if !url.starts_with("https://") && !url.starts_with("http://") => {
            Some("drift.registry.sources.problem.url")
        }
        SourceKind::Github if !github() => Some("drift.registry.sources.problem.github"),
        SourceKind::AzureDevops if !azure() => Some("drift.registry.sources.problem.azure"),
        _ => None,
    }
}

fn ready(source: &RegistrySource) -> bool {
    !source.name.trim().is_empty() && !source.url.trim().is_empty() && problem(source).is_none()
}

fn blank(kind: RegistryKind) -> RegistrySource {
    RegistrySource {
        id: String::new(),
        name: String::new(),
        kind,
        source: SourceKind::Url,
        url: String::new(),
        r#ref: String::new(),
        path: String::new(),
        has_token: false,
        allow_http: false,
        ca_pem: None,
    }
}

/// Which registries a page's sources are.
fn kind_of(section: Section) -> RegistryKind {
    match section {
        Section::Mcp => RegistryKind::Mcp,
        _ => RegistryKind::Plugins,
    }
}

/// The whole list with `edited` in it, as the engine saves it.
fn with(saved: &[RegistrySource], edited: Draft) -> Vec<SourceInput> {
    let keep = |source: &RegistrySource| SourceInput {
        source: source.clone(),
        token: None,
    };
    let mut source = edited.source;
    for text in [&mut source.name, &mut source.url, &mut source.r#ref, &mut source.path] {
        *text = text.trim().to_string();
    }
    source.ca_pem = source.ca_pem.filter(|pem| !pem.trim().is_empty());
    let input = SourceInput {
        source,
        token: edited.token.map(|token| token.trim().to_string()),
    };
    let mut list: Vec<SourceInput> = saved.iter().map(keep).collect();
    let id = &input.source.id;
    match list.iter().position(|held| !id.is_empty() && held.source.id == *id) {
        Some(at) => list[at] = input,
        None => list.push(input),
    }
    list
}

fn saved(settings: &Settings) -> &[RegistrySource] {
    let engine = settings.engine.as_ref();
    engine
        .and_then(|engine| engine.registry_sources.as_deref())
        .unwrap_or_default()
}

impl Shell {
    pub fn open_sources(&mut self, cx: &mut Context<Self>) {
        self.edit_registry(|registry| registry.sources = Some(Sources::default()), cx);
    }

    /// Leaves the page being edited, or the list, which may have changed what the registry holds.
    fn leave_sources(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        settings.error = None;
        let sources = &mut settings.registry.sources;
        if sources.as_mut().is_some_and(|sources| sources.draft.take().is_none()) {
            *sources = None;
            self.read_offered(true, cx);
        }
        cx.notify();
    }

    fn edit_source(&mut self, edit: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        self.edit_registry(
            |registry| {
                if let Some(draft) = registry.sources.as_mut().and_then(|sources| sources.draft.as_mut()) {
                    edit(draft);
                }
            },
            cx,
        );
    }

    fn write_source(&mut self, source: Option<RegistrySource>, cx: &mut Context<Self>) {
        self.edit_registry(
            |registry| {
                if let Some(sources) = &mut registry.sources {
                    sources.draft = source.map(|source| Draft { source, token: None });
                }
            },
            cx,
        );
    }

    fn save_source(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        let draft = settings
            .registry
            .sources
            .as_ref()
            .and_then(|sources| sources.draft.clone());
        if let Some(draft) = draft.filter(|draft| ready(&draft.source)) {
            let list = with(saved(settings), draft);
            self.put_sources(list, cx);
        }
    }

    fn remove_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(settings) = self.settings() else { return };
        let list = saved(settings)
            .iter()
            .filter(|source| source.id != id)
            .map(|source| SourceInput {
                source: source.clone(),
                token: None,
            })
            .collect();
        self.put_sources(list, cx);
    }

    fn put_sources(&mut self, list: Vec<SourceInput>, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let Some(sources) = &mut settings.registry.sources else {
            return;
        };
        if std::mem::replace(&mut sources.busy, true) {
            return;
        }
        self.ask(
            async move { Ok(client.put_registry_sources(&list).await) },
            |settings, put| {
                if let Some(sources) = &mut settings.registry.sources {
                    sources.busy = false;
                }
                match put {
                    Ok(engine) => {
                        settings.engine = Some(engine);
                        if let Some(sources) = &mut settings.registry.sources {
                            sources.draft = None;
                        }
                    }
                    Err(error) => settings.error = Some(error.to_string()),
                }
            },
            cx,
        );
    }
}

pub fn render(settings: &Settings, sources: &Sources, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let back = back("sources-back").on_click(cx.listener(|shell, _, _, cx| shell.leave_sources(cx)));
    let body = match &sources.draft {
        Some(draft) => form(draft, sources.busy, window, cx),
        None => list(settings, sources.busy, cx),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(back)
        .children(body)
        .into_any_element()
}

fn title(text: &'static str) -> AnyElement {
    div()
        .text_size(text_px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(t(text))
        .into_any_element()
}

fn list(settings: &Settings, busy: bool, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let kind = kind_of(settings.section);
    let about = match kind {
        RegistryKind::Plugins => "drift.registry.sources.pluginsDescription",
        RegistryKind::Mcp => "drift.registry.sources.mcpDescription",
    };
    let mut lines: Vec<AnyElement> = saved(settings)
        .iter()
        .filter(|source| source.kind == kind)
        .map(|source| source_row(source, busy, cx))
        .collect();
    let read = settings.engine.is_some();
    if lines.is_empty() {
        lines.push(panel::plain(t(match (read, settings.error.is_some()) {
            (true, _) => "drift.registry.sources.empty",
            (false, true) => "drift.registry.sources.loadFailed",
            (false, false) => "common.loading",
        })));
    }
    // Adding to a list that was not read would take the place of the saved one.
    let add = read.then(|| {
        rows::button("source-add", t("drift.registry.sources.add"))
            .on_click(cx.listener(move |shell, _, _, cx| shell.write_source(Some(blank(kind)), cx)))
            .into_any_element()
    });
    vec![
        rows::group_with(t("drift.registry.sources"), add, lines),
        panel::plain(t(about)),
    ]
}

fn source_row(source: &RegistrySource, busy: bool, cx: &mut Context<Shell>) -> AnyElement {
    let (edited, removed) = (source.clone(), source.id.clone());
    let mut place = source.url.clone();
    if !source.r#ref.is_empty() {
        place = format!("{place} @ {}", source.r#ref);
    }
    let mut badges = vec![rows::badge(t(words(source.source).name), color::ink_muted(), false)];
    if source.has_token {
        badges.push(rows::badge(
            t("drift.registry.sources.hasToken"),
            color::ink_muted(),
            false,
        ));
    }
    let edit = panel::icon_button(
        format!("source-edit-{}", source.id),
        "icons/square-pen.svg",
        t("common.edit"),
    );
    let remove = panel::icon_button(
        format!("source-remove-{}", source.id),
        "icons/trash.svg",
        t("drift.registry.sources.remove"),
    );
    let actions = match busy {
        true => [control::disabled(edit), control::disabled(remove)],
        false => [
            edit.on_click(cx.listener(move |shell, _, _, cx| shell.write_source(Some(edited.clone()), cx))),
            remove.on_click(cx.listener(move |shell, _, _, cx| shell.remove_source(&removed, cx))),
        ],
    };
    panel::item(Item {
        id: format!("source-{}", source.id).into(),
        logo: None,
        title: source.name.clone().into(),
        badges,
        lines: vec![
            div()
                .truncate()
                .font_family(type_::code_font())
                .cut(place)
                .into_any_element(),
        ],
        actions: actions.into_iter().map(|action| action.into_any_element()).collect(),
    })
    .into_any_element()
}

fn code(placeholder: &'static str) -> Look {
    Look {
        code: true,
        placeholder: placeholder.into(),
        ..Look::default()
    }
}

/// What typing in a box changes.
type Set = fn(&mut Draft, String);

fn typed(id: &str, (given, look): (&str, Look), set: Set, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look { live: true, ..look };
    let save: fields::Save = Rc::new(move |shell, text, cx| shell.edit_source(|draft| set(draft, text), cx));
    fields::line([fields::saved(id.to_string(), (given, look), save, window, cx)])
}

/// Small print under a box, red when it says what is wrong.
fn hinted(field: AnyElement, hint: &'static str, wrong: bool) -> AnyElement {
    let ink = if wrong { color::danger() } else { color::ink_faint() };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(field)
        .child(div().text_size(text_px(12.)).text_color(ink).child(t(hint)))
        .into_any_element()
}

fn form(draft: &Draft, busy: bool, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let source = &draft.source;
    let words = words(source.source);
    let name = typed(
        "source-name",
        (&source.name, Look::default()),
        |draft, text| draft.source.name = text,
        window,
        cx,
    );
    let options = KINDS
        .map(|(kind, key)| (key.into(), t(self::words(kind).name).into()))
        .to_vec();
    let kind = rows::dropdown(
        "source-kind",
        Dropdown::one(options, kind_key(source.source)),
        Rc::new(|shell, key, cx| {
            let kind = KINDS.iter().find(|(_, known)| *known == key).map(|(kind, _)| *kind);
            shell.edit_source(|draft| draft.source.source = kind.unwrap_or_default(), cx);
        }),
        cx,
    );
    let place = typed(
        "source-url",
        (&source.url, code(words.example)),
        |draft, text| draft.source.url = text,
        window,
        cx,
    );
    let place = match problem(source) {
        Some(problem) => hinted(place, problem, true),
        None => place,
    };
    let mut parts = vec![
        title(match source.id.is_empty() {
            true => "drift.registry.sources.add",
            false => "drift.registry.sources.editTitle",
        }),
        fields::labelled("drift.registry.sources.name", true, name),
        fields::labelled(
            "drift.registry.sources.kindLabel",
            true,
            hinted(div().flex().child(kind).into_any_element(), words.hint, false),
        ),
        fields::labelled(words.location, true, place),
    ];
    parts.extend(inside(source, window, cx));
    if let Some(label) = words.token {
        parts.extend(trust(draft, label, window, cx));
    }
    parts.push(buttons(ready(source) && !busy, cx));
    vec![
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .max_w(px(704.))
            .children(parts)
            .into_any_element(),
    ]
}

/// Where the document is inside a repository or folder.
fn inside(source: &RegistrySource, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let mut parts = Vec::new();
    if matches!(source.source, SourceKind::Github | SourceKind::AzureDevops) {
        let branch = typed(
            "source-ref",
            (&source.r#ref, code("main")),
            |draft, text| draft.source.r#ref = text,
            window,
            cx,
        );
        let branch = hinted(branch, "drift.registry.sources.refHint", false);
        parts.push(fields::labelled("drift.registry.sources.ref", false, branch));
    }
    if source.source != SourceKind::Url {
        let path = typed(
            "source-path",
            (&source.path, code("registry.json")),
            |draft, text| draft.source.path = text,
            window,
            cx,
        );
        let path = hinted(path, "drift.registry.sources.pathHint", false);
        parts.push(fields::labelled("drift.registry.sources.path", false, path));
    }
    parts
}

/// What a source over the network is reached with: its token, plain http, and an extra certificate.
fn trust(draft: &Draft, label: &'static str, window: &mut Window, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let kept = draft.source.has_token && draft.token.is_none();
    let look = Look {
        masked: true,
        ..code(if draft.source.has_token {
            "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"
        } else {
            ""
        })
    };
    let given = draft.token.as_deref().unwrap_or_default();
    let token = typed(
        "source-token",
        (given, look),
        |draft, text| draft.token = Some(text),
        window,
        cx,
    );
    let says = match kept {
        true => "drift.registry.sources.tokenKept",
        false => "drift.registry.sources.tokenHint",
    };
    let pem = draft.source.ca_pem.as_deref().unwrap_or_default();
    let save: fields::Save = Rc::new(|shell, text, cx| shell.edit_source(|draft| draft.source.ca_pem = Some(text), cx));
    let pem = fields::area(
        "source-pem",
        (pem, "-----BEGIN CERTIFICATE-----", (4, 10)),
        save,
        window,
        cx,
    );
    let mut parts = vec![fields::labelled(label, false, hinted(token, says, false))];
    if draft.source.source == SourceKind::Url {
        parts.push(rows::switch(
            "source-http",
            (
                t("drift.registry.sources.allowHttp").into(),
                t("drift.registry.sources.allowHttpHint").into(),
            ),
            Some(draft.source.allow_http),
            Rc::new(|shell, cx| shell.edit_source(|draft| draft.source.allow_http = !draft.source.allow_http, cx)),
            cx,
        ));
    }
    parts.push(fields::labelled(
        "drift.registry.sources.caPem",
        false,
        hinted(pem, "drift.registry.sources.caPemHint", false),
    ));
    parts
}

fn buttons(ready: bool, cx: &mut Context<Shell>) -> AnyElement {
    let cancel = rows::button("source-cancel", t("common.cancel"))
        .on_click(cx.listener(|shell, _, _, cx| shell.write_source(None, cx)));
    let save = control::button("source-save", t("common.save"), Tone::Solid).py(px(4.));
    let save = match ready {
        true => save.on_click(cx.listener(|shell, _, _, cx| shell.save_source(cx))),
        false => control::disabled(save),
    };
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(cancel)
        .child(save)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(kind: SourceKind, url: &str) -> RegistrySource {
        RegistrySource {
            name: "Acme".into(),
            source: kind,
            url: url.into(),
            ..blank(RegistryKind::Plugins)
        }
    }

    #[test]
    fn a_location_is_checked_for_its_kind() {
        let wrong = |kind, url| problem(&source(kind, url)).is_some();
        assert!(!wrong(SourceKind::Url, "https://a.test/r.json") && wrong(SourceKind::Url, "a.test"));
        assert!(wrong(SourceKind::Url, "http://a.test/r.json"));
        assert!(
            !wrong(SourceKind::Github, "https://github.com/a/b") && wrong(SourceKind::Github, "https://a.test/a/b")
        );
        assert!(wrong(SourceKind::AzureDevops, "https://dev.azure.com/a/b"));
        assert!(!wrong(SourceKind::Folder, "\\\\share\\registry"));
        let mut plain = source(SourceKind::Url, "http://a.test/r.json");
        plain.allow_http = true;
        assert!(ready(&plain) && !ready(&source(SourceKind::Url, " ")));
    }

    #[test]
    fn saving_one_source_keeps_the_others_and_their_tokens() {
        let mut held = source(SourceKind::Url, "https://a.test/r.json");
        held.id = "one".into();
        let mut other = held.clone();
        other.id = "two".into();
        let mut edited = held.clone();
        edited.name = " Renamed ".into();
        let draft = Draft {
            source: edited,
            token: Some(" new ".into()),
        };
        let list = with(&[held.clone(), other], draft);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].source.name.as_str(), list[0].token.as_deref()),
            ("Renamed", Some("new"))
        );
        assert_eq!(list[1].token, None);

        let added = Draft {
            source: source(SourceKind::Url, "https://b.test/r.json"),
            token: None,
        };
        assert_eq!(with(&[held], added).len(), 2);
    }
}
