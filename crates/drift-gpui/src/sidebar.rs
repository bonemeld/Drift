//! The sidebar: workspaces with their conversations, newest first, and Settings at the foot.

use std::sync::Arc;

use drift_types::session::Session;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, Image, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, WindowControlArea, canvas, div, img,
    prelude::FluentBuilder as _, svg,
};

use gpui_kit::component::input::{Escape, Input};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};

use crate::app::{Shell, WorkspaceEntry};
use crate::attention::Waiting;
use crate::design::{Cut as _, color, control, corner_px, icon_px, motion, px, reach, slim, text_px, touch};
use crate::i18n::{t, t_with};
use crate::sidebar_keys::{Place, show_row};
use crate::work::Background;

/// How many more conversations "Load more" lists at a time.
const MORE: usize = 5;

/// How far in every row starts, a workspace's and its conversations' alike.
const INSET: f32 = 8.;

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let open = shell.open_session(cx);
    let list = match shell.search.showing() {
        true => crate::search::results(shell, cx),
        false if shell.loaded && shell.workspaces.is_empty() => {
            let line = div()
                .px(px(8.))
                .py(px(16.))
                .text_size(text_px(12.))
                .text_color(color::ink_faint())
                .child(t("drift.sidebar.empty"));
            vec![line.into_any_element()]
        }
        false => {
            let blocks = shell.workspaces.iter().map(|entry| {
                let block = workspace(shell, entry, open.as_deref(), cx);
                (entry.info.id.clone(), block)
            });
            shell.reorder.arrange(blocks.collect(), &shell.sidebar_keys.list)
        }
    };
    let search = row_button("search", "icons/search.svg")
        .when(shell.search.open, |button| button.bg(color::selected()))
        .on_click(cx.listener(|shell, _, window, cx| shell.toggle_search(window, cx)));

    div()
        .relative()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(shell.sidebar_width))
        .when(slim(), |sidebar| sidebar.w_full().border_r_0())
        .h_full()
        .bg(color::sidebar())
        .border_r_1()
        .border_color(color::edge_soft())
        .child(
            div()
                .id("sidebar-top")
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(reach(44., 56.))
                .pl(px(16.))
                .pr(px(8.))
                .window_control_area(WindowControlArea::Drag)
                .child(crate::host::heading(shell, cx))
                .child(
                    // Without this the window's drag area behind the buttons takes their clicks.
                    div()
                        .flex()
                        .flex_shrink_0()
                        .gap(px(2.))
                        .occlude()
                        .child(control::hinted(
                            search,
                            shell.hint("drift.search.sessions.placeholder", "searchSessions"),
                        ))
                        .child(control::hinted(
                            row_button("archive-open", "icons/archive.svg")
                                .on_click(cx.listener(|shell, _, window, cx| shell.open_archive(window, cx))),
                            shell.hint("drift.sidebar.archived", "archivedSessions"),
                        ))
                        .child(control::hinted(
                            row_button("add-workspace", "icons/plus.svg")
                                .on_click(cx.listener(|shell, _, window, cx| shell.add_workspace(window, cx))),
                            shell.hint("drift.sidebar.addWorkspace", "addWorkspace"),
                        )),
                ),
        )
        .children(crate::host::tabs(shell, cx))
        .children(shell.render_shared(cx))
        .children(crate::search::field(shell, cx))
        .child(
            div()
                .id("sidebar-list")
                .track_focus(&shell.sidebar_keys.focus)
                .track_scroll(&shell.sidebar_keys.list)
                .on_key_down(cx.listener(Shell::sidebar_key))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .px(px(8.))
                .pb(px(8.))
                .children(list),
        )
        .children(crate::reorder::follow(shell, cx))
        .child(
            div()
                .id("sidebar-settings")
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(10.))
                .h(reach(32., 48.))
                .mx(px(8.))
                .my(px(6.))
                .px(px(9.))
                .rounded(corner_px(6.))
                .cursor_pointer()
                .hover(|row| row.bg(color::hover()))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.open_settings(crate::settings::Section::General, window, cx)
                }))
                .child(
                    svg()
                        .path("icons/settings.svg")
                        .size(icon_px(14.))
                        .text_color(color::ink_muted()),
                )
                .child(
                    div()
                        .text_size(text_px(13.))
                        .text_color(color::ink_muted())
                        .child(t("sidebar.settings")),
                ),
        )
        .children((!slim()).then(|| crate::arrange::resize_handle(cx)))
}

/// Marks the row the keyboard is on.
fn ringed(row: Stateful<Div>, shell: &Shell, place: &Place) -> Stateful<Div> {
    let on = shell.sidebar_keys.at.as_ref() == Some(place);
    row.border_1()
        .border_color(match on {
            true => color::accent().opacity(0.7),
            false => gpui_kit::transparent_black(),
        })
        .when(on, |row| {
            let (reveal, list) = (shell.sidebar_keys.reveal.clone(), shell.sidebar_keys.list.clone());
            let ring = shell.sidebar_keys.ring.clone();
            let follow = move |bounds, window: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
                ring.set(bounds);
                if reveal.take() && show_row(&list, bounds) {
                    window.refresh();
                }
            };
            row.child(canvas(follow, |_, _, _, _| {}).absolute().size_full())
        })
}

/// A small square button of a row: quiet until the pointer is on it.
fn row_button(id: impl Into<SharedString>, icon: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(reach(28., 40.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::hover()))
        .child(svg().path(icon).size(icon_px(14.)).text_color(color::ink_faint()))
}

fn workspace(shell: &Shell, entry: &WorkspaceEntry, open: Option<&str>, cx: &mut Context<Shell>) -> Div {
    let id = entry.info.id.clone();
    let active = shell.selected_workspace.as_deref() == Some(id.as_str());
    let collapsed = shell.prefs.collapsed.contains(&id);
    let group = SharedString::from(format!("ws-{id}"));
    let new_thread = row_button(SharedString::from(format!("new-{id}")), "icons/square-pen.svg").on_click({
        let id = id.clone();
        cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            shell.new_chat(id.clone(), window, cx);
        })
    });
    let header = div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(reach(40., 48.))
        .pl(px(INSET))
        .pr(px(6.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .when(active, |row| row.bg(color::hover()))
        .hover(|row| row.bg(color::hover()))
        .map(|row| ringed(row, shell, &Place::Workspace(id.clone())))
        .on_click({
            let id = id.clone();
            cx.listener(move |shell, _, _, cx| {
                if !shell.reorder.dragged() {
                    shell.toggle_collapsed(&id, cx);
                }
            })
        })
        .child(workspace_tile(entry))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(text_px(14.))
                .text_color(match active {
                    true => color::ink(),
                    false => color::ink_muted(),
                })
                .cut(entry.info.name.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .when(!active && !touch(), |actions| {
                    actions.invisible().group_hover(group, |actions| actions.visible())
                })
                // A finger holds the row for the same menu.
                .children((!touch()).then(|| crate::menus::workspace_more(&id, cx)))
                .child(new_thread),
        );
    let header = {
        let shell = cx.entity().downgrade();
        let id = id.clone();
        crate::reorder::handle(header, &id, cx)
            .map(control::held)
            .context_menu(move |menu, _, _| crate::menus::workspace_menu(menu, &shell, &id))
    };
    if collapsed {
        return div().child(header);
    }

    let hidden = entry.sessions.len().saturating_sub(entry.shown);
    let mut rows = Vec::new();
    let mut days = shell.prefs.day_dividers.then(crate::arrange::Days::new);
    for session in entry.sessions.iter().take(entry.shown) {
        rows.extend(days.as_mut().and_then(|days| days.heading(session.updated_at)));
        rows.push(session_row(shell, session, open == Some(session.id.as_str()), cx));
        rows.extend(child_rows(shell, &session.id, 0, open, cx));
    }
    let empty = entry.sessions.is_empty().then(|| {
        div()
            .h(px(28.))
            .pl(px(INSET + 1.))
            .flex()
            .items_center()
            .text_size(text_px(12.))
            .text_color(color::ink_faint())
            .child(t("drift.thread.empty"))
    });
    let more = (hidden > 0).then(|| {
        let count = hidden.min(MORE).to_string();
        paging(
            &id,
            "more",
            t_with("drift.thread.loadMore", &[("count", &count)]),
            Some(MORE),
            cx,
        )
    });
    let less = (entry.shown > crate::app::SHOWN && entry.sessions.len() > crate::app::SHOWN)
        .then(|| paging(&id, "less", t("drift.thread.showLess").to_string(), None, cx));

    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(header)
        .children(rows)
        .children(empty)
        .child(div().flex().children(more).children(less))
}

/// "Load more" or "Show less" under a workspace's conversations.
fn paging(workspace: &str, what: &str, label: String, more: Option<usize>, cx: &mut Context<Shell>) -> AnyElement {
    let id = workspace.to_string();
    div()
        .id(SharedString::from(format!("{what}-{workspace}")))
        .flex()
        .items_center()
        .h(px(28.))
        .pl(px(INSET + 1.))
        .pr(px(8.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .hover(|row| row.text_color(color::ink_muted()))
        .on_click(cx.listener(move |shell, _, _, cx| shell.show(&id, more, cx)))
        .child(label)
        .into_any_element()
}

fn workspace_tile(entry: &WorkspaceEntry) -> AnyElement {
    tile(&entry.info.name, &entry.info.path, entry.icon.as_ref(), 20.)
}

/// A workspace's image, or its initials on its folder's hue, `size` points square.
pub fn tile(name: &str, path: &str, icon: Option<&Arc<Image>>, size: f32) -> AnyElement {
    if let Some(icon) = icon {
        return img(icon.clone())
            .size(px(size))
            .rounded(corner_px(size / 4.))
            .into_any_element();
    }
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(corner_px(size / 4.))
        .bg(tile_color(path))
        .text_size(px(size * 0.465))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui_kit::white().opacity(0.85))
        .child(initials(name))
        .into_any_element()
}

/// The first letters of a workspace name's first two words, as its tile shows them.
pub fn initials(name: &str) -> String {
    let words = name.split([' ', '-', '_', '.']).filter(|word| !word.is_empty());
    let letters: String = words.take(2).filter_map(|word| word.chars().next()).collect();
    match letters.is_empty() {
        true => name.chars().take(1).collect::<String>().to_uppercase(),
        false => letters.to_uppercase(),
    }
}

/// A muted hue picked by the folder, as the web app picks it, so a workspace keeps its tile colour.
fn tile_color(path: &str) -> gpui_kit::Hsla {
    const HUES: [f32; 6] = [212., 262., 330., 24., 96., 168.];
    let hash = path
        .encode_utf16()
        .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit.into()));
    let hue = HUES[hash.unsigned_abs() as usize % HUES.len()];
    gpui_kit::hsla(hue / 360., 0.24, 0.31, 1.)
}

fn title(session: &Session) -> String {
    match session.title.as_str() {
        "" => t("drift.thread.untitled").to_string(),
        title => title.to_string(),
    }
}

fn session_row(shell: &Shell, session: &Session, open: bool, cx: &mut Context<Shell>) -> AnyElement {
    let id = session.id.clone();
    let title = title(session);
    let group = SharedString::from(format!("s-{id}"));
    let fork = row_button(SharedString::from(format!("fork-{id}")), "icons/git-branch.svg").on_click({
        let id = id.clone();
        cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            shell.fork_session(id.clone(), None, window, cx);
        })
    });
    let fork = control::hinted(fork, t("drift.slash.fork.active.description"));
    let archive = row_button(SharedString::from(format!("archive-{id}")), "icons/archive.svg").on_click({
        let id = id.clone();
        cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            shell.archive(id.clone(), window, cx);
        })
    });
    let archive = control::hinted(archive, t("command.session.archive"));
    let row = div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(reach(32., 44.))
        .pl(px(INSET))
        .pr(px(6.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .when(open, |row| row.bg(color::selected()))
        .hover(move |row| row.bg(color::hovered(open)))
        .map(|row| ringed(row, shell, &Place::Session(id.clone())))
        .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(id.clone()), window, cx)))
        .children(status_dot(shell, &session.id));
    let menu = {
        let shell = cx.entity().downgrade();
        let id = session.id.clone();
        move |menu, window: &mut gpui_kit::Window, cx: &mut Context<PopupMenu>| {
            crate::menus::session_menu(menu, &shell, &id, window, cx)
        }
    };
    if shell.menus.renaming.as_deref() == Some(session.id.as_str()) && !shell.menus.in_header {
        let field = div()
            .flex_1()
            .min_w_0()
            .text_size(text_px(13.))
            .capture_action(cx.listener(|shell, _: &Escape, _, cx| {
                cx.stop_propagation();
                shell.finish_rename(false, cx);
            }))
            // The box's own margins, so the title stays where it was.
            .mx(px(-12.))
            .child(Input::new(&shell.menus.rename).appearance(false));
        return row.child(field).into_any_element();
    }
    row.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(text_px(13.))
            .text_color(match open {
                true => color::ink(),
                false => color::ink_muted(),
            })
            .cut(title),
    )
    .child(
        div()
            .flex_shrink_0()
            .text_size(text_px(11.))
            .text_color(color::ink_faint().opacity(0.75))
            .when(!touch(), |age| age.group_hover(group.clone(), |age| age.invisible()))
            .child(age(session.updated_at)),
    )
    .when(!touch(), |row| {
        row.child(
            div()
                .absolute()
                .right(px(3.))
                .flex()
                .invisible()
                .group_hover(group, |actions| actions.visible())
                .child(fork)
                .child(archive),
        )
    })
    .map(control::held)
    .context_menu(menu)
    .into_any_element()
}

/// The subagents' conversations under `parent` worth seeing now: at work, queued, waiting on the user, open, or
/// over one that is, nested by depth.
fn child_rows(
    shell: &Shell,
    parent: &str,
    depth: usize,
    open: Option<&str>,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for child in shell.work.children(parent) {
        let nested = child_rows(shell, &child.id, depth + 1, open, cx);
        let shown = !nested.is_empty()
            || open == Some(child.id.as_str())
            || shell.running.contains(&child.id)
            || shell.work.working(&child.id)
            || shell.attention.waiting(&child.id).is_some();
        if shown {
            rows.push(child_row(shell, child, depth, open == Some(child.id.as_str()), cx));
            rows.extend(nested);
        }
    }
    rows
}

fn child_row(shell: &Shell, child: &Session, depth: usize, open: bool, cx: &mut Context<Shell>) -> AnyElement {
    let id = child.id.clone();
    let mark = match shell.work.background_worker(&child.id) {
        true => control::hinted(
            div()
                .id(SharedString::from(format!("bg-{id}")))
                .flex()
                .justify_center()
                .w(px(12.))
                .child(
                    svg()
                        .path("icons/layers.svg")
                        .size(icon_px(12.))
                        .text_color(color::accent().opacity(0.8)),
                ),
            t("drift.task.background"),
        )
        .into_any_element(),
        false => div()
            .w(px(12.))
            .flex_shrink_0()
            .text_center()
            .text_size(text_px(11.))
            .text_color(color::ink_faint())
            .child("\u{21b3}")
            .into_any_element(),
    };
    div()
        .id(SharedString::from(format!("child-{id}")))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(reach(28., 40.))
        .pl(px(20. + depth as f32 * 14.))
        .pr(px(8.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .when(open, |row| row.bg(color::selected()))
        .hover(move |row| row.bg(color::hovered(open)))
        .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(id.clone()), window, cx)))
        .child(mark)
        .children(status_dot(shell, &child.id))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(text_px(12.))
                .text_color(match open {
                    true => color::ink(),
                    false => color::ink_faint(),
                })
                .cut(title(child)),
        )
        .into_any_element()
}

/// What a conversation is doing, as a mark before its title: waiting on the user, waiting on its background work,
/// at work, queued, or refused.
fn status_dot(shell: &Shell, session_id: &str) -> Option<AnyElement> {
    let dot = |name: &str| {
        div()
            .id(SharedString::from(format!("{name}-{session_id}")))
            .size(px(6.))
            .flex_shrink_0()
            .rounded_full()
    };
    if let Some(waiting) = shell.attention.waiting(session_id) {
        let what = match waiting {
            Waiting::Permission => "drift.thread.waitingForPermission",
            Waiting::Answer => "drift.thread.waitingForAnswer",
        };
        return Some(control::hinted(dot("waiting").bg(color::warn()), t(what)).into_any_element());
    }
    let running = shell.running.contains(session_id);
    let background = shell.work.background(session_id);
    let waits = match running {
        true => shell.work.only_waits(session_id),
        false => background != Background::default(),
    };
    if waits && shell.prefs.look.waiting {
        let hourglass = div()
            .id(SharedString::from(format!("hourglass-{session_id}")))
            .flex_shrink_0()
            .child(crate::thinking::waiting_mark(format!("turning-{session_id}"), 12.));
        return Some(control::hinted(hourglass, waiting_text(background)).into_any_element());
    }
    if running {
        let working = control::hinted(dot("working").bg(color::accent()), t("drift.thread.working"));
        let id = SharedString::from(format!("pulse-{session_id}"));
        return Some(motion::breathe(working, id).into_any_element());
    }
    if shell.work.queued(session_id) {
        let ring = dot("queued").border_1().border_color(color::accent().opacity(0.7));
        return Some(control::hinted(ring, t("drift.task.queued.description")).into_any_element());
    }
    shell.failed.contains(session_id).then(|| {
        control::hinted(dot("failed").bg(color::danger()), t("notification.session.error.title")).into_any_element()
    })
}

/// "Waiting on 2 workers, 1 command".
pub fn waiting_text(work: Background) -> String {
    match work_text(work) {
        Some(what) => t_with("drift.waiting.on", &[("work", &what)]),
        None => t("drift.waiting").to_string(),
    }
}

/// "2 workers, 1 command"; none when nothing runs.
pub fn work_text(work: Background) -> Option<String> {
    let count = |count: usize, one: &'static str, other: &'static str| {
        t_with(if count == 1 { one } else { other }, &[("count", &count.to_string())])
    };
    let workers = count(work.workers, "drift.stop.workers.one", "drift.stop.workers.other");
    let commands = count(work.commands, "drift.stop.commands.one", "drift.stop.commands.other");
    Some(match (work.workers, work.commands) {
        (0, 0) => return None,
        (_, 0) => workers,
        (0, _) => commands,
        _ => t_with("drift.stop.both", &[("workers", &workers), ("commands", &commands)]),
    })
}

pub fn age(updated_at: i64) -> String {
    let now = crate::clock::now_ms();
    let seconds = (now - updated_at).max(0) / 1000;
    let (key, count) = match seconds {
        0..60 => return t("common.time.justNow").to_string(),
        60..3600 => ("common.time.minutesAgo.short", seconds / 60),
        3600..86_400 => ("common.time.hoursAgo.short", seconds / 3600),
        _ => ("common.time.daysAgo.short", seconds / 86_400),
    };
    t_with(key, &[("count", &count.to_string())])
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn a_tile_takes_the_first_letters_of_two_words() {
        assert_eq!(initials("drift-gpui"), "DG");
        assert_eq!(initials("Gta6"), "G");
        assert_eq!(initials("my big project"), "MB");
        assert_eq!(initials("..."), ".");
    }
}
