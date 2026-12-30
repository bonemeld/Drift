//! Tool calls in the transcript: one call's row, and the rows that stand for several ("Read 3 files", "Ran 2
//! commands"), each opening to what is inside.

use drift_types::session::{PartRow, ToolStatus};
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, canvas, div, prelude::FluentBuilder as _, svg,
};

use super::groups::{self, At};
use super::{Scene, body, delegate, files, findings, message, note, picture, shell};
use crate::design::{Cut as _, color, control, corner_px, icon_px, motion, px, reach, shimmer, text_px, touch, type_};
use crate::i18n::{find, t, t_with};
use crate::prefs::{CommandRows, Look};
use crate::tools::{Call, Kind, capitalized, file_name};
use gpui_kit::component::menu::ContextMenuExt as _;

/// How long a command runs before its output opens by itself, so quick ones never flash open.
const SHELL_OPEN_AFTER_MS: i64 = 5000;
/// The hover group every row's header is, so its title and chevron answer the pointer.
const HEAD: &str = "tool-head";

/// The time a call took, or has taken so far; `None` before it starts.
pub(super) fn elapsed(call: &Call, now: i64) -> Option<i64> {
    let start = call.started_at.filter(|_| call.status != ToolStatus::Pending)?;
    let end = match call.active() {
        true => now,
        false => call.finished_at.unwrap_or(start),
    };
    Some((end - start).max(0))
}

/// `12s`, `3m 07s`, `1h 02m`; under a second says nothing worth the space.
pub fn duration_label(ms: i64) -> Option<String> {
    let seconds = ms / 1000;
    let padded = |value: i64| format!("{value:02}");
    match seconds {
        ..1 => None,
        1..60 => Some(t_with(
            "drift.message.duration.seconds",
            &[("seconds", &seconds.to_string())],
        )),
        60..3600 => Some(t_with(
            "drift.message.duration.minutes",
            &[
                ("minutes", &(seconds / 60).to_string()),
                ("seconds", &padded(seconds % 60)),
            ],
        )),
        _ => Some(t_with(
            "drift.message.duration.hours",
            &[
                ("hours", &(seconds / 3600).to_string()),
                ("minutes", &padded(seconds / 60 % 60)),
            ],
        )),
    }
}

/// Wall time at least one call ran: calls side by side count once, the gaps between them not at all.
fn covered(calls: &[Call], now: i64) -> Option<i64> {
    let mut spans: Vec<(i64, i64)> = calls
        .iter()
        .filter_map(|call| {
            let start = call.started_at.filter(|_| call.status != ToolStatus::Pending)?;
            let end = match call.active() {
                true => now,
                false => call.finished_at?,
            };
            Some((start, end.max(start)))
        })
        .collect();
    spans.sort_unstable();
    let (mut from, mut to) = *spans.first()?;
    let mut total = 0;
    for (start, end) in spans.into_iter().skip(1) {
        if start <= to {
            to = to.max(end);
            continue;
        }
        total += to - from;
        (from, to) = (start, end);
    }
    Some(total + to - from)
}

fn timing(ms: Option<i64>) -> Option<AnyElement> {
    let label = duration_label(ms?)?;
    Some(
        div()
            .flex_shrink_0()
            .font_family(type_::code_font())
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(label)
            .into_any_element(),
    )
}

/// A row's clickable line: what it holds, and whether it is open.
pub(super) fn header(id: SharedString, open: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .group(HEAD)
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(reach(28., 32.))
        .min_w_0()
        // The text lines up with the reply's; what the pointer lights reaches past it.
        .mx(px(-6.))
        .px(px(6.))
        .rounded(corner_px(6.))
        .overflow_hidden()
        .cursor_pointer()
        .text_size(text_px(14.))
        .when(open, |header| header.bg(color::hover()))
        .hover(|header| header.bg(color::hover()))
}

/// What a row is: muted until the pointer is on its header, with light crossing it while it is at work.
pub(super) fn title(id: &str, text: String, active: bool, mono: bool) -> AnyElement {
    let title = div()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::ink_muted())
        .group_hover(HEAD, |title| title.text_color(color::ink()))
        .min_w_0()
        .truncate()
        .when(mono, |title| {
            title.font_family(type_::code_font()).text_size(text_px(12.))
        });
    match active {
        true => shimmer(title, SharedString::from(format!("at-work-{id}")), text),
        false => title.child(text).into_any_element(),
    }
}

/// What follows a row's title: it gives way first, and the title only once nothing of it is left.
pub(super) fn subtitle(text: String, mono: bool) -> AnyElement {
    let mut subtitle = div().min_w_0().truncate();
    subtitle.style().flex_shrink = Some(1000.);
    subtitle
        .text_color(color::ink_faint())
        .map(|subtitle| match mono {
            true => subtitle.font_family(type_::code_font()).text_size(text_px(12.)),
            false => subtitle.text_size(text_px(13.)),
        })
        .cut(text)
        .into_any_element()
}

/// What a row ends with, at the right edge of the column so it is in the same place on every one: the pictures it
/// returned, what can be done to it, how long it took and whether it is open.
pub(super) fn end(
    pictures: Option<AnyElement>,
    action: Option<AnyElement>,
    limit: Option<AnyElement>,
    took: Option<i64>,
    chevron: Option<AnyElement>,
) -> AnyElement {
    div()
        .ml_auto()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(8.))
        .children(pictures)
        .children(action)
        .children(limit)
        .children(timing(took))
        .child(div().w(px(12.)).flex_shrink_0().children(chevron))
        .into_any_element()
}

pub(super) fn chevron(open: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .when(!open && !touch(), |chevron| {
            chevron.invisible().group_hover(HEAD, |chevron| chevron.visible())
        })
        .child(motion::chevron(open, 12., color::ink_faint()))
        .into_any_element()
}

pub(super) fn waiting_dot(id: &str) -> AnyElement {
    let dot = div()
        .id(SharedString::from(format!("waits-{id}")))
        .size(px(6.))
        .flex_shrink_0()
        .rounded_full()
        .bg(color::warn());
    control::hinted(dot, t("drift.status.waitingForPermission")).into_any_element()
}

/// `+12 -3`: how much a change added and took away.
fn stats(diff: &str) -> AnyElement {
    let body = diff
        .lines()
        .filter(|line| !line.starts_with("+++") && !line.starts_with("---"));
    let (mut added, mut removed) = (0, 0);
    for line in body {
        match line.as_bytes().first() {
            Some(b'+') => added += 1,
            Some(b'-') => removed += 1,
            _ => {}
        }
    }
    div()
        .flex()
        .flex_shrink_0()
        .gap(px(6.))
        .font_family(type_::code_font())
        .text_size(text_px(12.))
        .child(div().text_color(color::ok()).child(format!("+{added}")))
        .child(div().text_color(color::danger()).child(format!("-{removed}")))
        .into_any_element()
}

/// Whether a call's row is open when the user has not said: a command that has run a while shows its output.
fn opens_itself(call: &Call, now: i64, look: &Look) -> bool {
    if call.status == ToolStatus::Error {
        return look.errors_open;
    }
    if call.name != "bash" {
        return false;
    }
    let running_for = call.started_at.map_or(0, |start| now - start);
    match look.command_rows {
        CommandRows::Collapsed => false,
        CommandRows::Open => true,
        CommandRows::Running => call.status == ToolStatus::Running && running_for >= SHELL_OPEN_AFTER_MS,
    }
}

/// A row a search's cursor is in has a bar beside it.
pub fn tinted(row: AnyElement, found: bool) -> AnyElement {
    match found {
        true => div()
            .min_w_0()
            .relative()
            .child(row)
            .child(
                div()
                    .absolute()
                    .left(px(-8.))
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .rounded_full()
                    .bg(color::accent()),
            )
            .into_any_element(),
        false => row,
    }
}

pub fn call_row(scene: &Scene, at: At, row: &PartRow) -> Option<AnyElement> {
    let found = scene.transcript.found_in(&row.id);
    if !(found && scene.transcript.reveals_match()) {
        return Some(tinted(call(scene, at, row)?, found));
    }
    let (drawn, spot) = crate::spot::watch(|| call(scene, at, row));
    let entity = scene.entity.downgrade();
    let show = canvas(
        move |top, window, cx| {
            let target = spot.target(top);
            if let Some(target) = target {
                window.request_autoscroll(target);
            }
            // Once this frame is done, as the conversation is being drawn.
            cx.defer(move |cx| {
                entity
                    .update(cx, |transcript, cx| transcript.match_shown(target.is_some(), cx))
                    .ok();
            });
        },
        |_, (), _, _| {},
    );
    let row = div()
        .min_w_0()
        .relative()
        .child(drawn?)
        .child(show.absolute().top_0().left_0().size(px(24.)));
    Some(tinted(row.into_any_element(), found))
}

pub(super) fn row_icon(path: &'static str) -> impl IntoElement {
    svg()
        .path(path)
        .size(icon_px(14.))
        .flex_shrink_0()
        .text_color(color::ink_faint())
}

fn script_details(scene: &Scene, at: At) -> Option<AnyElement> {
    let message = scene.transcript.messages.get(at.message)?;
    let part = super::groups::folded_script(message, at.part)?;
    let source = call_row(scene, At { part, ..at }, &message.parts[part])?;
    Some(div().ml(px(12.)).child(source).into_any_element())
}

/// One call: its title, what it acted on, how it went, and under it what it returned.
fn call(scene: &Scene, at: At, row: &PartRow) -> Option<AnyElement> {
    let call = scene.transcript.call(&row.part)?;
    if call.hidden() {
        return None;
    }
    if let Some(delegated) = delegate::row(scene, at, row, &call) {
        return Some(delegated);
    }
    if findings::is_card(&call) {
        return Some(findings::card(scene, row, &call));
    }
    let label = call.label();
    let waiting = scene.transcript.awaits(&row.part);
    let active = call.active() && !waiting;
    let open = scene
        .transcript
        .opened(&row.id)
        .unwrap_or_else(|| opens_itself(&call, scene.now, &scene.transcript.look));
    let shell = call.name == "bash";
    let said = match &label.called {
        Some(name) => format!("{} {name}", t("drift.tool.called")),
        None => label.title.clone(),
    };

    let failed = call.status == ToolStatus::Error;
    let error = failed.then(|| {
        svg()
            .path("icons/ban.svg")
            .size(icon_px(14.))
            .flex_shrink_0()
            .text_color(color::danger())
    });
    let shows_subtitle = !label.subtitle.is_empty() && !(shell && open);
    let asking = waiting.then(|| {
        div()
            .flex_shrink_0()
            .text_size(text_px(12.))
            .text_color(color::warn().opacity(0.9))
            .child(t("drift.status.waitingForPermission"))
    });

    // A command that ran out of time took its limit, whatever the clock says after.
    let took = elapsed(&call, scene.now).map(|ms| match shell::limit(&call) {
        Some((limit, true)) => ms.min(limit),
        _ => ms,
    });
    // One in the background goes on after its call, which ended as it started.
    let process = call
        .meta
        .and_then(|meta| scene.transcript.process(meta.process_id.as_deref()?));
    let took = process.map_or(took, |process| {
        Some(process.ended_at.unwrap_or(scene.now) - process.started_at)
    });

    let entity = scene.entity.clone();
    let key = row.id.clone();
    let path = call.text("filePath").to_string();
    let head = header(SharedString::from(format!("call-{}", row.id)), open)
        .on_click(move |_, _, cx| {
            entity.update(cx, |transcript, cx| transcript.toggle(&key, open, at.message, cx));
        })
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            if event.click_count == 2 && !path.is_empty() {
                crate::paths::copy(&path, cx);
            }
        })
        .children(error)
        .children((!failed && !waiting).then(|| row_icon(call.icon())))
        .children(waiting.then(|| waiting_dot(&row.id)))
        .child(title(&row.id, said, active, label.title_mono))
        .children(shows_subtitle.then(|| subtitle(label.subtitle.clone(), label.mono)))
        .children(call.diff().map(stats))
        .children(asking)
        .child(end(
            (!open)
                .then(|| picture::thumbnails(scene, &picture::returned(&call)))
                .flatten(),
            super::tool_move::button(scene, row, &call, None, &label.title),
            shell::limit_status(&call),
            took,
            (!active).then(|| chevron(open)),
        ));
    let generated = picture::generated(&call)
        .and_then(|hash| picture::view(scene, hash))
        .map(|view| div().ml(px(4.)).child(view));

    let inside = open.then(|| body::render(scene, row, &call)).flatten();
    let shown = div()
        .id(SharedString::from(format!("call-row-{}", row.id)))
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_w_0()
        .child(head)
        .children(generated)
        .children(inside)
        .children(open.then(|| script_details(scene, at)).flatten());
    let targets = files::targets(&call);
    if targets.is_empty() {
        return Some(shown.into_any_element());
    }
    let entity = scene.entity.clone();
    Some(
        shown
            .context_menu(move |menu, _, _| files::menu(menu, &targets, &entity))
            .into_any_element(),
    )
}

/// The rows of what a group holds, inset under its header.
fn children(scene: &Scene, members: &[At]) -> AnyElement {
    let rows = members.iter().filter_map(|at| message::part(scene, *at));
    div()
        .flex()
        .flex_col()
        .ml(px(7.))
        .pl(px(14.))
        .border_l_1()
        .border_color(color::edge())
        .children(rows)
        .into_any_element()
}

/// The calls a group holds, with the row each lives in.
fn calls<'a>(scene: &'a Scene, members: &[At]) -> Vec<(&'a PartRow, Call<'a>)> {
    members
        .iter()
        .filter_map(|at| {
            let row = scene.transcript.part(*at)?;
            Some((row, scene.transcript.call(&row.part)?))
        })
        .collect()
}

/// What a group holds besides its calls: how many of each kind, and whether one tells of something that failed.
#[derive(Default)]
struct Asides {
    counts: Vec<(Kind, usize)>,
    failed: bool,
}

impl Asides {
    fn of(scene: &Scene, members: &[At]) -> Self {
        let mut asides = Self::default();
        let parts = members.iter().filter_map(|at| scene.transcript.part(*at));
        for row in parts.filter(|row| Call::of(&row.part).is_none()) {
            if let Some(kind) = groups::kind(&row.part) {
                counted(&mut asides.counts, kind);
            }
            asides.failed |= note::failed(&row.part);
        }
        asides
    }

    /// "got 2 messages", "1 subagent finished": over with, whatever still runs.
    fn phrases(&self) -> impl Iterator<Item = String> {
        let said = |(kind, count): &(Kind, usize)| counted_phrase("run", kind.key(), false, *count);
        self.counts.iter().map(said)
    }
}

fn counted(counts: &mut Vec<(Kind, usize)>, kind: Kind) {
    match counts.iter_mut().find(|(known, _)| *known == kind) {
        Some((_, count)) => *count += 1,
        None => counts.push((kind, 1)),
    }
}

/// A group's own line and, open, its calls. `key` names the group for as long as what it starts with does.
struct GroupRow<'a> {
    key: String,
    /// The one its calls share, or that of what its heading names first.
    icon: &'static str,
    members: &'a [At],
    heading: String,
    /// What comes after the heading: the call running now, or the one thing the group touched.
    detail: Option<AnyElement>,
    waiting: bool,
    running: bool,
    failed: bool,
    /// How many of its commands went on in the background and still run.
    background: usize,
    took: Option<i64>,
}

impl GroupRow<'_> {
    /// The pictures the group's calls returned, at the end of its closed row.
    fn thumbnails(&self, scene: &Scene) -> Option<AnyElement> {
        let hashes: Vec<&str> = calls(scene, self.members)
            .iter()
            .flat_map(|(_, call)| picture::returned(call))
            .collect();
        picture::thumbnails(scene, &hashes)
    }

    fn render(self, scene: &Scene) -> AnyElement {
        let said_open = scene.transcript.opened(&self.key).unwrap_or(false);
        let open = said_open || self.waiting;
        let thumbnails = (!open).then(|| self.thumbnails(scene)).flatten();
        let message = self.members.first().map_or(0, |at| at.message);
        let entity = scene.entity.clone();
        let key = self.key.clone();
        let asking = self.waiting.then(|| {
            div()
                .flex_shrink_0()
                .text_size(text_px(12.))
                .text_color(color::warn().opacity(0.9))
                .child(t("notification.permission.title"))
        });
        let failed = self.failed.then(|| {
            div()
                .flex_shrink_0()
                .text_size(text_px(12.))
                .text_color(color::danger())
                .child(t("drift.run.failed"))
        });
        let background = (self.background > 0).then(|| {
            let key = match self.background {
                1 => "drift.run.background.one",
                _ => "drift.run.background.other",
            };
            div()
                .flex_shrink_0()
                .text_size(text_px(12.))
                .text_color(color::accent().opacity(0.8))
                .child(format!("· {}", t_with(key, &[("count", &self.background.to_string())])))
        });
        let head = header(SharedString::from(format!("group-{}", self.key)), open)
            .on_click(move |_, _, cx| {
                entity.update(cx, |transcript, cx| transcript.toggle(&key, said_open, message, cx));
            })
            .children(self.waiting.then(|| waiting_dot(&self.key)))
            .children((!self.waiting).then(|| row_icon(self.icon)))
            .child(title(&self.key, self.heading, self.running && !self.waiting, false))
            .children(self.detail)
            .children(background)
            .children(failed)
            .children(asking)
            .child(end(thumbnails, None, None, self.took, Some(chevron(open))));

        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .child(head)
            .children(open.then(|| children(scene, self.members)))
            .into_any_element()
    }
}

/// The icon of every one of `calls`, when they have the same.
fn shared_icon(calls: &[Call]) -> Option<&'static str> {
    let first = calls.first()?.icon();
    calls.iter().all(|call| call.icon() == first).then_some(first)
}

/// What a looking call looked at: a file or folder by name, a search by its pattern.
fn explored_target(call: &Call) -> String {
    match call.name {
        "read" => file_name(call.text("filePath")),
        "list" => match file_name(call.text("path")) {
            name if name.is_empty() => call.text("path").to_string(),
            name => name,
        },
        _ => call.text("pattern").to_string(),
    }
}

/// The three ways of looking, in the order a summary names them, with what each touched.
fn explored_counts(calls: &[(&PartRow, Call)]) -> Vec<(&'static str, Vec<String>)> {
    let mut seen: Vec<(&'static str, Vec<String>)> =
        vec![("read", Vec::new()), ("search", Vec::new()), ("list", Vec::new())];
    for (row, call) in calls {
        let (kind, key) = match call.name {
            // A file or folder counts once however often it was read, by its full path.
            "read" => (0, call.text("filePath").to_string()),
            "list" => (2, call.text("path").to_string()),
            _ => (1, row.id.clone()),
        };
        let key = if key.is_empty() { row.id.clone() } else { key };
        if !seen[kind].1.contains(&key) {
            seen[kind].1.push(key);
        }
    }
    seen.retain(|(_, targets)| !targets.is_empty());
    seen
}

/// A phrase such as `read 2 files` in the past, or the present while a call still runs.
fn counted_phrase(family: &str, kind: &str, running: bool, count: usize) -> String {
    let tense = if running { "running" } else { "done" };
    let number = if count == 1 { "one" } else { "other" };
    let key = format!("drift.{family}.{kind}.{tense}.{number}");
    find(&key).map_or(key.clone(), |phrase| phrase.replace("{{count}}", &count.to_string()))
}

/// Reads, searches and listings in a row: "Read 3 files, searched 2 patterns", or the one thing by name.
pub fn explored(scene: &Scene, members: &[At]) -> Option<AnyElement> {
    if let [only] = members {
        return call_row(scene, *only, scene.transcript.part(*only)?);
    }
    let calls = calls(scene, members);
    let first = scene.transcript.part(*members.first()?)?;
    let asides = Asides::of(scene, members);
    let running = calls.iter().any(|(_, call)| call.active());
    let waiting = calls.iter().any(|(row, _)| scene.transcript.awaits(&row.part));
    let counts = explored_counts(&calls);
    let current = calls
        .iter()
        .rev()
        .find(|(_, call)| call.active())
        .or(calls.last())
        .map(|(_, call)| explored_target(call))
        .unwrap_or_default();

    // A run that touched one file, folder or search names it: "Read drift.wit".
    let single = match counts.as_slice() {
        [(kind, targets)] if targets.len() == 1 && !current.is_empty() && asides.counts.is_empty() => Some(*kind),
        _ => None,
    };
    let (heading, detail) = match single {
        Some(kind) => {
            let tense = if running { "running" } else { "done" };
            let phrase = find(&format!("drift.explored.{kind}.{tense}.single")).unwrap_or("{{target}}");
            let before = phrase.split("{{target}}").next().unwrap_or_default().trim();
            (capitalized(before), Some(subtitle(current, false)))
        }
        None => {
            let phrases: Vec<String> = counts
                .iter()
                .map(|(kind, targets)| counted_phrase("explored", kind, running, targets.len()))
                .chain(asides.phrases())
                .collect();
            let detail = (!current.is_empty()).then(|| subtitle(format!("· {current}"), false));
            (capitalized(&phrases.join(", ")), detail)
        }
    };
    let only_calls: Vec<Call> = calls.iter().map(|(_, call)| *call).collect();

    Some(
        GroupRow {
            key: format!("explored:{}", first.id),
            icon: shared_icon(&only_calls).unwrap_or(match counts.first() {
                Some(("read", _)) => "icons/file-text.svg",
                _ => "icons/search.svg",
            }),
            members,
            heading,
            detail,
            waiting,
            running,
            failed: asides.failed,
            background: 0,
            took: covered(&only_calls, scene.now),
        }
        .render(scene),
    )
}

/// What groups, in a row: "Ran 2 commands, fetched 1 page, got 3 messages".
pub fn run(scene: &Scene, members: &[At]) -> Option<AnyElement> {
    let calls = calls(scene, members);
    let first = scene.transcript.part(*members.first()?)?;
    let mut asides = Asides::of(scene, members);
    let current = calls.iter().rev().find(|(_, call)| call.active());
    let running = current.is_some();
    let waiting = calls.iter().any(|(row, _)| scene.transcript.awaits(&row.part));
    let failed = asides.failed || calls.iter().any(|(_, call)| call.failed());

    // How many of each kind the run holds; edits count distinct files.
    let mut counts: Vec<(Kind, usize)> = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    for (_, call) in &calls {
        match call.kind() {
            Some(Kind::Edits) => {
                for path in call.edited_paths() {
                    if !files.contains(&path) {
                        files.push(path);
                    }
                }
            }
            Some(kind) => counted(&mut counts, kind),
            None => {}
        }
    }
    if !files.is_empty() {
        counts.push((Kind::Edits, files.len()));
    }
    counts.sort_unstable_by_key(|(kind, _)| *kind);
    asides.counts.sort_unstable_by_key(|(kind, _)| *kind);
    let phrases: Vec<String> = counts
        .iter()
        .map(|(kind, count)| counted_phrase("run", kind.key(), running, *count))
        .chain(asides.phrases())
        .collect();

    // While a call runs the row says which; a finished run shows only its summary.
    let detail = current
        .map(|(_, call)| match call.name {
            "bash" => call.command_label().0.lines().next().unwrap_or_default().to_string(),
            _ => call.label().subtitle,
        })
        .filter(|detail| !detail.is_empty())
        .map(|detail| subtitle(format!("· {detail}"), false));
    let only_calls: Vec<Call> = calls.iter().map(|(_, call)| *call).collect();

    Some(
        GroupRow {
            key: format!("run:{}", first.id),
            icon: shared_icon(&only_calls).unwrap_or_else(|| {
                counts
                    .iter()
                    .chain(&asides.counts)
                    .next()
                    .map_or(Kind::Other, |(kind, _)| *kind)
                    .icon()
            }),
            members,
            heading: capitalized(&phrases.join(", ")),
            detail,
            waiting,
            running,
            failed,
            background: calls
                .iter()
                .filter(|(row, call)| scene.transcript.runs_on(call) || delegate::at_work(scene, row, call))
                .count(),
            took: covered(&only_calls, scene.now),
        }
        .render(scene),
    )
}
