//! The archive, opened from the sidebar: workspaces taken off it and archived conversations, each with a restore
//! until the purge seven days on.

use std::sync::Arc;

use drift_engine::session::types::Session;
use drift_engine::store::{RemovedWorkspace, Workspace};
use gpui_kit::{
    AnyElement, Context, FontWeight, Image, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, svg,
};

use crate::app::Shell;
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::engine::Error;
use crate::i18n::{t, t_with};
use crate::modal::Modal;

const DAY_MS: i64 = 86_400_000;
/// How long the engine keeps what is archived or removed.
const KEPT_MS: i64 = 7 * DAY_MS;

#[derive(Default)]
pub struct Archive {
    pub read: bool,
    workspaces: Vec<(RemovedWorkspace, Option<Arc<Image>>)>,
    threads: Vec<Session>,
}

impl Shell {
    pub fn open_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_modal(Modal::Archive(Archive::default()), None, window, cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let read =
                async { Ok::<_, Error>((client.removed_workspaces().await?, client.archived_sessions().await?)) };
            let read = read.await;
            this.update(cx, |this, cx| {
                let (workspaces, threads) = match read {
                    Ok(read) => read,
                    Err(error) => {
                        this.close_modal(cx);
                        return this.fail(&error, cx);
                    }
                };
                if let Some(Modal::Archive(archive)) = &mut this.modal.open {
                    archive.read = true;
                    archive.threads = threads;
                    archive.workspaces = workspaces
                        .into_iter()
                        .map(|removed| {
                            let icon = crate::app::workspace_icon(&removed.workspace.icon);
                            (removed, icon)
                        })
                        .collect();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts a removed workspace back on the sidebar with its conversations, then opens `then`, or selects it.
    fn restore_workspace(
        &mut self,
        workspace: Workspace,
        then: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_modal(cx);
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let restored = async {
                let restored = client.add_workspace(workspace.path, workspace.name).await?;
                let sessions = client.sessions(&restored.id, crate::app::SESSIONS).await?;
                Ok::<_, Error>((restored, sessions))
            };
            let restored = restored.await;
            this.update_in(cx, |this, window, cx| {
                let (workspace, sessions) = match restored {
                    Ok(restored) => restored,
                    Err(error) => return this.fail(&error, cx),
                };
                this.put_workspace(&workspace);
                for session in &sessions {
                    this.put_session(session);
                }
                this.selected_workspace = Some(workspace.id);
                if then.is_some() {
                    this.open(then, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Brings an archived conversation back, with its workspace when that was removed too, and opens it.
    fn restore_thread(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let removed = match &self.modal.open {
            Some(Modal::Archive(archive)) => archive
                .threads
                .iter()
                .find(|thread| thread.id == session_id)
                .and_then(|thread| removed_workspace(archive, &thread.workspace_id))
                .map(|removed| removed.workspace.clone()),
            _ => None,
        };
        self.close_modal(cx);
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let restored = client.archive(&session_id, false).await;
            this.update_in(cx, |this, window, cx| match (restored, removed) {
                (Err(error), _) => this.fail(&error, cx),
                (Ok(session), Some(workspace)) => this.restore_workspace(workspace, Some(session.id), window, cx),
                (Ok(session), None) => {
                    this.put_session(&session);
                    this.open(Some(session.id), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

fn removed_workspace<'a>(archive: &'a Archive, id: &str) -> Option<&'a RemovedWorkspace> {
    archive
        .workspaces
        .iter()
        .map(|(removed, _)| removed)
        .find(|removed| removed.workspace.id == id)
}

/// When what was archived or removed at `since` goes for good.
fn expiry(since: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    expiry_at(since, now)
}

fn expiry_at(since: i64, now: i64) -> String {
    let left = since + KEPT_MS - now;
    if since == 0 || left <= 0 {
        return t("drift.archive.deletesSoon").to_string();
    }
    let days = (left + DAY_MS - 1) / DAY_MS;
    t_with("drift.archive.deletesInDays", &[("days", &days.to_string())])
}

fn section(title: &str, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .mb(px(2.))
                .text_size(text_px(10.9))
                .text_color(color::ink_faint())
                .child(title.to_uppercase()),
        )
        .children(rows)
        .into_any_element()
}

/// The restore button at a row's end.
fn restore(
    id: String,
    cx: &mut Context<Shell>,
    on: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> AnyElement {
    let button = div()
        .id(SharedString::from(format!("restore-{id}")))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::overlay()))
        .on_click(cx.listener(move |shell, _, window, cx| on(shell, window, cx)))
        .child(
            svg()
                .path("icons/rotate-ccw.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        );
    control::hinted(button, t("drift.titlebar.restore")).into_any_element()
}

/// A row: its title over where it was and when it goes, which stays whole however long the place is.
fn row(title: String, place: String, since: i64, tile: Option<AnyElement>, restore: AnyElement) -> AnyElement {
    let detail = div()
        .flex()
        .text_size(text_px(12.))
        .text_color(color::ink_faint())
        .child(div().min_w_0().truncate().child(place))
        .child(div().flex_shrink_0().child(format!(" \u{b7} {}", expiry(since))));
    let body = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(text_px(14.))
                .text_color(color::ink())
                .child(title),
        )
        .child(detail);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(corner_px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .px(px(12.))
        .py(px(10.))
        .hover(|row| row.border_color(color::edge()).bg(color::raised().opacity(0.5)))
        .children(tile)
        .child(body)
        .child(restore)
        .into_any_element()
}

fn workspace_rows(archive: &Archive, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    archive
        .workspaces
        .iter()
        .map(|(removed, icon)| {
            let workspace = &removed.workspace;
            let tile = crate::sidebar::tile(&workspace.name, &workspace.path, icon.as_ref(), 28.);
            let back = workspace.clone();
            let button = restore(workspace.id.clone(), cx, move |shell, window, cx| {
                shell.restore_workspace(back.clone(), None, window, cx)
            });
            row(
                workspace.name.clone(),
                workspace.path.clone(),
                removed.removed_at,
                Some(tile),
                button,
            )
        })
        .collect()
}

fn thread_rows(shell: &Shell, archive: &Archive, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    archive
        .threads
        .iter()
        .map(|thread| {
            let workspace = shell
                .workspaces
                .iter()
                .map(|entry| &entry.info)
                .chain(archive.workspaces.iter().map(|(removed, _)| &removed.workspace))
                .find(|workspace| workspace.id == thread.workspace_id)
                .map_or_else(
                    || t("drift.archive.unknownWorkspace").to_string(),
                    |workspace| workspace.name.clone(),
                );
            let title = match thread.title.as_str() {
                "" => t("drift.thread.untitled").to_string(),
                title => title.to_string(),
            };
            let id = thread.id.clone();
            let button = restore(thread.id.clone(), cx, move |shell, window, cx| {
                shell.restore_thread(id.clone(), window, cx)
            });
            row(title, workspace, thread.archived_at.unwrap_or_default(), None, button)
        })
        .collect()
}

/// The archive's dialog: a header with the retention and a close button over the two lists.
pub fn render(shell: &Shell, archive: &Archive, cx: &mut Context<Shell>) -> AnyElement {
    let close = div()
        .id("archive-close")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(corner_px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(color::raised()))
        .on_click(cx.listener(|shell, _, _, cx| shell.close_modal(cx)))
        .child(
            svg()
                .path("icons/x.svg")
                .size(icon_px(16.))
                .text_color(color::ink_faint()),
        );
    let header = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(color::edge())
        .px(px(16.))
        .py(px(12.))
        .child(
            div()
                .child(
                    div()
                        .text_size(text_px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("drift.sidebar.archived")),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(text_px(12.))
                        .text_color(color::ink_faint())
                        .child(t("drift.archive.retention")),
                ),
        )
        .child(control::hinted(close, t("common.close")));
    let mut sections = Vec::new();
    if !archive.workspaces.is_empty() {
        sections.push(section(t("drift.sidebar.workspaces"), workspace_rows(archive, cx)));
    }
    if !archive.threads.is_empty() {
        sections.push(section(t("drift.archive.threads"), thread_rows(shell, archive, cx)));
    }
    if sections.is_empty() {
        let said = if archive.read {
            t("drift.archive.empty")
        } else {
            t("common.loading")
        };
        sections.push(
            div()
                .py(px(40.))
                .flex()
                .justify_center()
                .text_size(text_px(14.))
                .text_color(color::ink_faint())
                .child(said)
                .into_any_element(),
        );
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(header)
        .child(
            div()
                .id("archive-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(20.))
                .p(px(16.))
                .overflow_y_scroll()
                .children(sections),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, KEPT_MS, expiry_at};

    #[test]
    fn expiry_counts_whole_days_left_and_says_soon_once_due() {
        let now = 100 * DAY_MS;
        assert_eq!(expiry_at(now, now), "Deletes in 7d");
        assert_eq!(expiry_at(now - DAY_MS - 1, now), "Deletes in 6d");
        assert_eq!(expiry_at(now - KEPT_MS + 1, now), "Deletes in 1d");
        assert_eq!(expiry_at(now - KEPT_MS, now), "Deletes soon");
        assert_eq!(expiry_at(0, now), "Deletes soon");
    }
}
