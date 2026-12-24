//! The Registry tab: servers the user's own registries list, GitHub's most popular, and what either public registry
//! finds for a search. The official one is slow, so what it has more of comes in under the rest.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use drift_types::config::registry::RegistryFailure;
use drift_types::mcp::directory::{Directory, DirectoryServer, Searched};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};

use super::options::{self, InstallKind, InstallOption};
use crate::app::Shell;
use crate::design::{color, px, text_px};
use crate::i18n::{t, t_with};
use crate::meter::compact;
use crate::settings::fields::{self, Look};
use crate::settings::registry::{self, Card};
use crate::settings::{Settings, panel, rows};

/// Typing goes on for this long before the public registries are asked.
const PAUSE: Duration = Duration::from_millis(250);
const PAGE: usize = 48;

/// A server Drift can run, and the ways it can.
#[derive(Clone)]
pub struct Entry {
    pub server: DirectoryServer,
    pub options: Vec<InstallOption>,
}

fn entries(servers: Vec<DirectoryServer>) -> Vec<Entry> {
    let entries = servers.into_iter().map(|server| Entry {
        options: options::options(&server),
        server,
    });
    entries.filter(|entry| !entry.options.is_empty()).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Runs {
    #[default]
    Anywhere,
    Remote,
    Local,
}

/// The entry whose page is shown, how it is to run and what was typed for that.
pub struct Chosen {
    pub entry: Entry,
    pub at: usize,
    pub typed: HashMap<String, String>,
    /// Secrets shown rather than masked, by field.
    pub shown: HashSet<String>,
}

impl Chosen {
    fn new(entry: Entry) -> Self {
        Self {
            at: options::preferred(&entry.options),
            entry,
            typed: HashMap::new(),
            shown: HashSet::new(),
        }
    }

    pub fn option(&self) -> &InstallOption {
        &self.entry.options[self.at]
    }
}

#[derive(Default)]
pub struct Shelf {
    read: bool,
    loading: bool,
    own: Vec<Entry>,
    popular: Vec<Entry>,
    failures: Vec<RegistryFailure>,
    /// What each public registry found for the search, and how many are still being asked.
    github: Vec<Entry>,
    official: Vec<Entry>,
    asking: usize,
    /// Counts searches, so an answer to an earlier one is dropped.
    search: u64,
    runs: Runs,
    /// Pages of public servers shown past the first.
    more: usize,
    pub chosen: Option<Chosen>,
}

impl Shelf {
    fn take(&mut self, directory: Directory) {
        let (own, popular) = directory
            .servers
            .into_iter()
            .partition(|server| server.source_name.is_some());
        self.own = entries(own);
        self.popular = entries(popular);
        self.failures = directory.failures;
        self.read = true;
    }

    /// The logo of the server that installs as `name`.
    fn logo(&self, name: &str) -> Option<&String> {
        let mut known = self.own.iter().chain(&self.popular);
        let found = known.find(|entry| entry.server.install_name() == name);
        found.and_then(|entry| entry.server.image.as_ref())
    }
}

fn runs(entry: &Entry, wanted: Runs) -> bool {
    let remote = |option: &InstallOption| option.kind == InstallKind::Remote;
    match wanted {
        Runs::Anywhere => true,
        Runs::Remote => entry.options.iter().any(remote),
        Runs::Local => !entry.options.iter().all(remote),
    }
}

/// The user's own that match, the public ones, and what only the official registry has.
fn listed<'a>(shelf: &'a Shelf, query: &str) -> [Vec<&'a Entry>; 3] {
    let matching = |entry: &&Entry| runs(entry, shelf.runs) && (query.is_empty() || entry.server.score(query) > 0);
    let own = shelf.own.iter().filter(matching).collect();
    let mut names = HashSet::new();
    let mut public: Vec<&Entry> = shelf.popular.iter().filter(matching).collect();
    if !query.is_empty() {
        // GitHub also searches addresses, so "github" finds nearly everything there.
        public.extend(shelf.github.iter().filter(matching));
    }
    public.retain(|entry| names.insert(entry.server.name.as_str()));
    public.sort_by_cached_key(|entry| std::cmp::Reverse((entry.server.score(query), entry.server.stars)));
    let places: HashSet<&String> = public
        .iter()
        .filter_map(|entry| entry.server.repository.as_ref())
        .collect();
    let elsewhere = |entry: &&Entry| {
        let server = &entry.server;
        let known = names.contains(server.name.as_str());
        !known && server.repository.as_ref().is_none_or(|place| !places.contains(place))
    };
    let more = shelf.official.iter().filter(|_| !query.is_empty());
    let more = more.filter(|entry| runs(entry, shelf.runs)).filter(elsewhere).collect();
    [own, public, more]
}

impl Shell {
    /// Reads what is listed before a search, again when `fresh`; what was read before stays shown meanwhile.
    pub fn read_mcp_directory(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        let shelf = &mut settings.mcp.shelf;
        if shelf.loading || (shelf.read && !fresh) {
            return;
        }
        shelf.loading = true;
        cx.spawn(async move |this, cx| {
            let read = client.mcp_directory(fresh).await;
            this.update(cx, |this, cx| {
                let Some(settings) = this.settings() else { return };
                settings.mcp.shelf.loading = false;
                match read {
                    Ok(directory) => settings.mcp.shelf.take(directory),
                    Err(error) => settings.error = Some(error.to_string()),
                }
                this.learn_mcp_logos();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Remembers the logos of installed servers the lists hold.
    fn learn_mcp_logos(&mut self) {
        let Some(settings) = self.settings() else { return };
        let mcp = &settings.mcp;
        let names = mcp.servers.iter().map(|server| &server.server.name);
        let found: Vec<(String, String)> = names
            .filter_map(|name| Some((name.clone(), mcp.shelf.logo(name)?.clone())))
            .collect();
        let known = &self.prefs.mcp_logos;
        let new: Vec<_> = found
            .into_iter()
            .filter(|(name, _)| !known.contains_key(name))
            .collect();
        if !new.is_empty() {
            self.prefs.update(|prefs| prefs.mcp_logos.extend(new));
        }
    }

    pub fn edit_shelf(&mut self, edit: impl FnOnce(&mut Shelf), cx: &mut Context<Self>) {
        if let Some(settings) = self.settings() {
            edit(&mut settings.mcp.shelf);
        }
        cx.notify();
    }

    /// Lists what matches at once, and asks the public registries when the typing pauses.
    fn search_mcp(&mut self, query: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let Some(settings) = self.settings() else { return };
        settings.registry.query.clone_from(&query);
        let shelf = &mut settings.mcp.shelf;
        shelf.search += 1;
        shelf.more = 0;
        shelf.github.clear();
        shelf.official.clear();
        let query = query.trim().to_string();
        shelf.asking = if query.chars().count() < 2 { 0 } else { 2 };
        let search = shelf.search;
        if shelf.asking == 0 {
            return cx.notify();
        }
        for registry in [Searched::Github, Searched::Official] {
            let (client, query) = (client.clone(), query.clone());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let wanted = this.update(cx, |this, _| this.mcp_search_is(search)).unwrap_or(false);
                if !wanted {
                    return;
                }
                let found = client.search_mcp_directory(registry, &query).await;
                this.update(cx, |this, cx| {
                    if !this.mcp_search_is(search) {
                        return;
                    }
                    this.edit_shelf(|shelf| shelf.answered(registry, found.unwrap_or_default()), cx);
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn mcp_search_is(&mut self, search: u64) -> bool {
        self.settings()
            .is_some_and(|settings| settings.mcp.shelf.search == search)
    }
}

impl Shelf {
    /// One that failed has simply found nothing: the others still show.
    fn answered(&mut self, registry: Searched, found: Vec<DirectoryServer>) {
        self.asking = self.asking.saturating_sub(1);
        let found = entries(found);
        match registry {
            Searched::Github => self.github = found,
            Searched::Official => self.official = found,
        }
    }
}

pub fn render(shell: &Shell, settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let shelf = &settings.mcp.shelf;
    let query = settings.registry.query.trim();
    let [own, public, more] = listed(shelf, query);
    let nothing = own.is_empty() && public.is_empty() && more.is_empty();
    let says = match () {
        () if !nothing => None,
        () if shelf.loading || shelf.asking > 0 => Some(t("common.loading")),
        () => Some(t("drift.mcp.registry.empty")),
    };
    let failures = shelf.failures.iter().map(|failure| {
        let named = [("name", failure.name.as_str()), ("error", failure.error.as_str())];
        registry::note(t_with("drift.registry.sources.failed", &named))
    });
    let mut parts = vec![search(settings, window, cx)];
    parts.extend(failures);
    parts.extend(says.map(panel::plain));
    let divided = !own.is_empty();
    if divided {
        parts.push(title(t("drift.registry.sources.yours")));
        parts.push(grid(shell, settings, &own, cx));
    }
    if divided && !public.is_empty() {
        parts.push(title(t("drift.mcp.registry")));
    }
    let shown = public.len().min(PAGE * (shelf.more + 1));
    if shown > 0 {
        parts.push(grid(shell, settings, &public[..shown], cx));
    }
    if public.len() > shown {
        let count = (public.len() - shown).to_string();
        let button = rows::button("mcp-more", t_with("drift.mcp.registry.more", &[("count", &count)]))
            .on_click(cx.listener(|shell, _, _, cx| shell.edit_shelf(|shelf| shelf.more += 1, cx)));
        parts.push(div().flex().justify_center().child(button).into_any_element());
    }
    if shelf.asking > 0 && !nothing {
        parts.push(panel::plain(t("drift.mcp.registry.searchingOfficial")));
    }
    if !more.is_empty() {
        parts.push(title(t("drift.mcp.registry.official")));
        parts.push(grid(shell, settings, &more, cx));
    }
    div().flex().flex_col().gap(px(12.)).children(parts).into_any_element()
}

fn title(text: &'static str) -> AnyElement {
    div()
        .text_size(text_px(12.))
        .text_color(color::ink_muted())
        .child(text)
        .into_any_element()
}

fn grid(shell: &Shell, settings: &Settings, entries: &[&Entry], cx: &mut Context<Shell>) -> AnyElement {
    let cards: Vec<AnyElement> = entries.iter().map(|entry| card(shell, settings, entry, cx)).collect();
    div().grid().grid_cols(2).gap(px(8.)).children(cards).into_any_element()
}

fn search(settings: &Settings, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look {
        placeholder: t("drift.mcp.registrySearch").into(),
        live: true,
        ..Look::default()
    };
    let save: fields::Save = Rc::new(|shell, text, cx| shell.search_mcp(text, cx));
    let query = fields::saved("mcp-search", (&settings.registry.query, look), save, window, cx);
    let options = [
        ("all", Runs::Anywhere),
        ("remote", Runs::Remote),
        ("local", Runs::Local),
    ];
    let now = options.iter().find(|(_, runs)| *runs == settings.mcp.shelf.runs);
    let labels = [
        t("drift.mcp.registry.filter.all"),
        t("drift.mcp.registry.filter.remote"),
        t("drift.mcp.registry.filter.local"),
    ];
    let named = options
        .iter()
        .zip(labels)
        .map(|((key, _), label)| ((*key).into(), label.into()));
    let runs = rows::segmented(
        "mcp-runs",
        named.collect(),
        now.map_or("all", |(key, _)| key),
        Rc::new(move |shell, key, cx| {
            let runs = options.iter().find(|(known, _)| *known == key);
            let runs = runs.map(|(_, runs)| *runs).unwrap_or_default();
            shell.edit_shelf(|shelf| shelf.runs = runs, cx);
        }),
        cx,
    );
    let sources = rows::button("registry-sources", t("drift.registry.sources"))
        .on_click(cx.listener(|shell, _, _, cx| shell.open_sources(cx)));
    fields::line([query, runs, sources.into_any_element()])
}

/// Who publishes it, and how many starred it.
pub fn byline(server: &DirectoryServer) -> String {
    let stars = (server.stars > 0).then(|| format!("\u{2605} {}", compact(server.stars)));
    let parts = [Some(server.publisher.clone()), stars].into_iter().flatten();
    parts.collect::<Vec<_>>().join(" \u{b7} ")
}

/// How it runs, and whether a key has to be typed first.
fn badges(entry: &Entry) -> Vec<AnyElement> {
    let own = entry.server.source_name.iter();
    let mut badges: Vec<AnyElement> = own.map(|name| rows::badge(name.clone(), color::warn(), true)).collect();
    let has = |kind: InstallKind| entry.options.iter().any(|option| option.kind == kind);
    if has(InstallKind::Remote) {
        badges.push(rows::badge(
            t("drift.mcp.registry.filter.remote"),
            color::accent(),
            true,
        ));
    }
    let local = [InstallKind::Npm, InstallKind::Pypi, InstallKind::Docker].into_iter();
    badges.extend(
        local
            .filter(|kind| has(*kind))
            .map(|kind| rows::badge(kind_name(kind), color::ink_muted(), false)),
    );
    if entry.options[options::preferred(&entry.options)].needs_typing() {
        badges.push(rows::badge(t("drift.mcp.registry.needsKey"), color::warn(), true));
    }
    badges
}

pub fn kind_name(kind: InstallKind) -> &'static str {
    match kind {
        InstallKind::Remote => t("drift.mcp.registry.filter.remote"),
        InstallKind::Npm => "npm",
        InstallKind::Pypi => "PyPI",
        InstallKind::Docker => "Docker",
    }
}

fn card(shell: &Shell, settings: &Settings, entry: &Entry, cx: &mut Context<Shell>) -> AnyElement {
    let server = &entry.server;
    let chosen = entry.clone();
    registry::card(
        shell,
        Card {
            id: format!(
                "mcp-card-{}-{}",
                server.source_name.as_deref().unwrap_or_default(),
                server.name
            ),
            image: server.image.as_deref(),
            name: server.shown_name(),
            by: byline(server),
            about: server.description.clone(),
            installed: settings.mcp.server(&server.install_name()).is_some(),
            badges: badges(entry),
        },
        move |shell, cx| {
            let chosen = Chosen::new(chosen.clone());
            shell.edit_shelf(|shelf| shelf.chosen = Some(chosen), cx);
        },
        cx,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn server(name: &str, title: &str, remote: bool) -> DirectoryServer {
        let (packages, remotes) = match remote {
            true => (json!([]), json!([{ "type": "sse", "url": "https://a.example/sse" }])),
            false => {
                let package = json!({ "transport": { "type": "stdio" }, "registryType": "npm", "identifier": "x" });
                (json!([package]), json!([]))
            }
        };
        serde_json::from_value(json!({
            "name": name, "title": title, "packages": packages, "remotes": remotes,
            "repository": format!("https://github.com/{name}"),
        }))
        .unwrap()
    }

    fn names(entries: &[&Entry]) -> Vec<String> {
        entries.iter().map(|entry| entry.server.title.clone()).collect()
    }

    #[test]
    fn a_search_joins_what_each_registry_found_and_shows_each_server_once() {
        let mut shelf = Shelf::default();
        let mine = DirectoryServer {
            source_name: Some("Team".into()),
            ..server("team/docs", "Team docs", false)
        };
        let unrunnable = DirectoryServer::default();
        shelf.take(Directory {
            servers: vec![
                mine,
                server("a/docs", "Docs", true),
                server("a/mail", "Mail", false),
                unrunnable,
            ],
            failures: Vec::new(),
        });
        shelf.asking = 2;
        shelf.answered(
            Searched::Github,
            vec![
                server("a/docs", "Docs", true),
                server("b/docs", "Pages", false),
                server("b/x", "X", true),
            ],
        );
        let mirror = DirectoryServer {
            repository: Some("https://github.com/a/docs".into()),
            ..server("mirror/docs", "Mirror", true)
        };
        shelf.answered(Searched::Official, vec![mirror, server("c/docs", "Other docs", true)]);
        assert_eq!(shelf.asking, 0);

        let [own, public, more] = listed(&shelf, "docs");
        assert_eq!(
            (names(&own), names(&public)),
            (vec!["Team docs".into()], vec!["Docs".into(), "Pages".into()])
        );
        assert_eq!(names(&more), ["Other docs"]);
        let [_, public, more] = listed(&shelf, "");
        assert_eq!(
            (public.len(), more.len()),
            (2, 0),
            "without a search only what was listed shows"
        );
        shelf.runs = Runs::Local;
        let [_, public, more] = listed(&shelf, "docs");
        assert_eq!((names(&public), more.len()), (vec!["Pages".into()], 0));
    }
}
