//! The sidebar: workspaces with their conversations, newest first, and Settings at the foot.

use drift_engine::session::types::Session;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WindowControlArea, div, img, prelude::FluentBuilder as _, px, rgb,
    svg,
};

use crate::app::{Shell, WorkspaceEntry};
use crate::attention::Waiting;
use crate::design::{color, control, motion};
use crate::i18n::{t, t_with};

/// How many more conversations "Load more" lists at a time.
const MORE: usize = 10;

pub const WIDTH: f32 = 256.;

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let open = shell.open_session(cx);
    let list = shell
        .workspaces
        .iter()
        .map(|entry| workspace(shell, entry, open.as_deref(), cx))
        .collect::<Vec<_>>();

    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(WIDTH))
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
                .h(px(48.))
                .pl(px(16.))
                .pr(px(10.))
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::ink_faint())
                        .child(t("drift.sidebar.workspaces")),
                )
                .child(top_icon("icons/search.svg"))
                .child(top_icon("icons/archive.svg"))
                .child(
                    row_button("add-workspace", "icons/plus.svg")
                        .ml(px(4.))
                        .on_click(cx.listener(|shell, _, window, cx| shell.add_workspace(window, cx))),
                ),
        )
        .child(
            div()
                .id("sidebar-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(8.))
                .pb(px(8.))
                .children(list),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(10.))
                .h(px(44.))
                .mx(px(8.))
                .mb(px(4.))
                .px(px(8.))
                .rounded(px(6.))
                .hover(|row| row.bg(color::hover()))
                .child(
                    svg()
                        .path("icons/settings.svg")
                        .size(px(16.))
                        .text_color(color::ink_muted()),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(color::ink_muted())
                        .child(t("sidebar.settings")),
                ),
        )
}

fn top_icon(path: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .ml(px(4.))
        .rounded(px(6.))
        .hover(|button| button.bg(color::raised()))
        .child(svg().path(path).size(px(14.)).text_color(color::ink_faint()))
}

/// A small square button of a row: quiet until the pointer is on it.
fn row_button(id: impl Into<SharedString>, icon: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(26.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .child(svg().path(icon).size(px(14.)).text_color(color::ink_faint()))
}

fn workspace(shell: &Shell, entry: &WorkspaceEntry, open: Option<&str>, cx: &mut Context<Shell>) -> AnyElement {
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
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(40.))
        .pl(px(8.))
        .pr(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(active, |row| row.bg(color::selected()))
        .hover(|row| row.bg(color::hover()))
        .on_click({
            let id = id.clone();
            cx.listener(move |shell, _, _, cx| shell.toggle_collapsed(&id, cx))
        })
        .child(workspace_tile(entry))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .text_color(match active {
                    true => color::ink(),
                    false => color::ink_muted(),
                })
                .child(entry.info.name.clone()),
        )
        .child(
            div()
                .when(!active, |actions| {
                    actions.invisible().group_hover(group, |actions| actions.visible())
                })
                .child(new_thread),
        );
    if collapsed {
        return div().mb(px(4.)).child(header).into_any_element();
    }

    let hidden = entry.sessions.len().saturating_sub(entry.shown);
    let rows = entry
        .sessions
        .iter()
        .take(entry.shown)
        .map(|session| session_row(shell, session, open == Some(session.id.as_str()), cx))
        .collect::<Vec<_>>();
    let empty = entry.sessions.is_empty().then(|| {
        div()
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .text_size(px(12.))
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
        .mb(px(10.))
        .child(header)
        .children(rows)
        .children(empty)
        .child(div().flex().children(more).children(less))
        .into_any_element()
}

/// "Load more" or "Show less" under a workspace's conversations.
fn paging(workspace: &str, what: &str, label: String, more: Option<usize>, cx: &mut Context<Shell>) -> AnyElement {
    let id = workspace.to_string();
    div()
        .id(SharedString::from(format!("{what}-{workspace}")))
        .flex()
        .items_center()
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(color::ink_faint())
        .hover(|row| row.text_color(color::ink_muted()))
        .on_click(cx.listener(move |shell, _, _, cx| shell.show(&id, more, cx)))
        .child(label)
        .into_any_element()
}

fn workspace_tile(entry: &WorkspaceEntry) -> AnyElement {
    if let Some(icon) = &entry.icon {
        return img(icon.clone()).size(px(20.)).rounded(px(5.)).into_any_element();
    }
    let letter = entry.info.name.chars().next().unwrap_or('?').to_uppercase().to_string();
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded(px(5.))
        .bg(tile_color(&entry.info.name))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color::ink())
        .child(letter)
        .into_any_element()
}

/// A muted colour picked by the name, so a workspace keeps its tile colour.
fn tile_color(name: &str) -> gpui_kit::Hsla {
    const TILES: [u32; 6] = [0x4b3a6e, 0x2f5d57, 0x6b4a32, 0x34506e, 0x5d3550, 0x4d5a2e];
    let hash = name
        .bytes()
        .fold(0u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(byte.into()));
    rgb(TILES[hash as usize % TILES.len()]).into()
}

fn session_row(shell: &Shell, session: &Session, open: bool, cx: &mut Context<Shell>) -> AnyElement {
    let id = session.id.clone();
    let running = shell.running.contains(&session.id);
    let title = match session.title.as_str() {
        "" => t("drift.thread.untitled").to_string(),
        title => title.to_string(),
    };
    let group = SharedString::from(format!("s-{id}"));
    let archive = row_button(SharedString::from(format!("archive-{id}")), "icons/archive.svg").on_click({
        let id = id.clone();
        cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            shell.archive(id.clone(), window, cx);
        })
    });
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .pl(px(8.))
        .pr(px(6.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(open, |row| row.bg(color::selected()))
        .hover(|row| row.bg(color::hover()))
        .on_click(cx.listener(move |shell, _, window, cx| shell.open(Some(id.clone()), window, cx)))
        .children(status_dot(shell, session, running))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.44))
                .text_color(color::ink())
                .when(open, |title| title.font_weight(FontWeight::MEDIUM))
                .child(title),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(10.4))
                .text_color(color::ink_faint().opacity(0.75))
                .group_hover(group.clone(), |age| age.invisible())
                .child(age(session.updated_at)),
        )
        .child(
            div()
                .absolute()
                .right(px(3.))
                .invisible()
                .group_hover(group, |actions| actions.visible())
                .child(archive),
        )
        .into_any_element()
}

/// What a conversation is doing, as a dot before its title: waiting on the user, or at work.
fn status_dot(shell: &Shell, session: &Session, running: bool) -> Option<AnyElement> {
    let dot = |name: &str| {
        div()
            .id(SharedString::from(format!("{name}-{}", session.id)))
            .size(px(6.))
            .flex_shrink_0()
            .rounded_full()
    };
    match (shell.attention.waiting(&session.id), running) {
        (Some(waiting), _) => {
            let what = match waiting {
                Waiting::Permission => "drift.thread.waitingForPermission",
                Waiting::Answer => "drift.thread.waitingForAnswer",
            };
            Some(control::hinted(dot("waiting").bg(color::warn()), t(what)).into_any_element())
        }
        (None, true) => {
            let working = control::hinted(dot("working").bg(color::accent()), t("drift.thread.working"));
            let id = SharedString::from(format!("pulse-{}", session.id));
            Some(motion::breathe(working, id).into_any_element())
        }
        (None, false) => None,
    }
}

fn age(updated_at: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    let seconds = (now - updated_at).max(0) / 1000;
    match seconds {
        0..60 => "Just now".into(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86_400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}
