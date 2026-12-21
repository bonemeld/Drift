//! The sidebar's menus: a conversation's (rename, back up, move to another workspace, fork, archive) and a
//! workspace's (edit, point at another folder, back up, import, remove), and what each does.

use std::path::PathBuf;

use drift_engine::api::workspaces::WorkspacePatch;
use drift_engine::session::backup::Backup;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{AppContext as _, Context, Entity, PathPromptOptions, SharedString, Subscription, WeakEntity, Window};

use crate::app::Shell;
use crate::i18n::{t, t_with};
use crate::modal::Modal;

/// The largest workspace icon image taken as it is.
const ICON_BYTES: usize = 512 * 1024;

pub struct Menus {
    /// The conversation whose title is being edited, in its sidebar row or in the header.
    pub renaming: Option<String>,
    /// The title is edited in the header rather than the sidebar.
    pub in_header: bool,
    pub rename: Entity<InputState>,
}

impl Menus {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> (Self, Subscription) {
        let rename = cx.new(|cx| InputState::new(window, cx));
        let typing = cx.subscribe_in(&rename, window, |shell, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => shell.finish_rename(true, cx),
            _ => {}
        });
        let menus = Self {
            renaming: None,
            in_header: false,
            rename,
        };
        (menus, typing)
    }
}

fn item(
    label: impl Into<SharedString>,
    shell: &WeakEntity<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> PopupMenuItem {
    let shell = shell.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        shell.update(cx, |shell, cx| act(shell, window, cx)).ok();
    })
}

/// A conversation's menu, as its row's right click opens it.
pub fn session_menu(
    menu: PopupMenu,
    shell: &WeakEntity<Shell>,
    session_id: &str,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(entity) = shell.upgrade() else {
        return menu;
    };
    let here = entity
        .read(cx)
        .session(session_id)
        .map(|session| session.workspace_id.clone());
    let targets: Vec<(String, String)> = entity
        .read(cx)
        .workspaces
        .iter()
        .filter(|entry| Some(&entry.info.id) != here.as_ref())
        .map(|entry| (entry.info.id.clone(), entry.info.name.clone()))
        .collect();
    let id = session_id.to_string();
    let to_move = (shell.clone(), id.clone());
    let menu = menu
        .item(item(t("drift.thread.rename"), shell, {
            let id = id.clone();
            move |shell, window, cx| shell.start_rename(id.clone(), window, cx)
        }))
        .item(item(t("drift.backup.thread"), shell, {
            let id = id.clone();
            move |shell, window, cx| shell.back_up(vec![id.clone()], window, cx)
        }))
        .submenu(t("drift.thread.moveToWorkspace"), window, cx, move |menu, _, _| {
            let (shell, id) = &to_move;
            if targets.is_empty() {
                return menu.item(PopupMenuItem::new(t("drift.thread.noOtherWorkspaces")).disabled(true));
            }
            targets.iter().fold(menu, |menu, (workspace, name)| {
                let (id, workspace) = (id.clone(), workspace.clone());
                menu.item(item(name.clone(), shell, move |shell, _, cx| {
                    shell.move_session(id.clone(), workspace.clone(), cx)
                }))
            })
        })
        .separator();
    menu.item(item(t("drift.thread.fork"), shell, {
        let id = id.clone();
        move |shell, window, cx| shell.fork_session(id.clone(), None, window, cx)
    }))
    .item(item(t("command.session.archive"), shell, move |shell, window, cx| {
        shell.archive(id.clone(), window, cx)
    }))
}

/// A workspace's menu, from its row's right click or its More button.
pub fn workspace_menu(menu: PopupMenu, shell: &WeakEntity<Shell>, workspace_id: &str) -> PopupMenu {
    let id = workspace_id.to_string();
    let with = |act: fn(&mut Shell, String, &mut Window, &mut Context<Shell>)| {
        let id = id.clone();
        move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| act(shell, id.clone(), window, cx)
    };
    menu.item(item(t("common.edit"), shell, with(Shell::edit_workspace)))
        .item(item(t("drift.workspace.move"), shell, with(Shell::retarget_workspace)))
        .item(item(t("drift.backup.workspace"), shell, with(Shell::back_up_workspace)))
        .item(item(t("drift.backup.import"), shell, with(Shell::import_into)))
        .separator()
        .item(item(t("drift.workspace.remove"), shell, with(Shell::ask_remove_workspace)).danger())
}

/// The More button on a workspace's row, opening its menu.
pub fn workspace_more(workspace_id: &str, cx: &mut Context<Shell>) -> impl gpui_kit::IntoElement {
    let shell = cx.entity().downgrade();
    let id = workspace_id.to_string();
    Button::new(SharedString::from(format!("more-{workspace_id}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/ellipsis.svg"))
        .tooltip(t("common.moreOptions"))
        .dropdown_menu(move |menu, _, _| workspace_menu(menu, &shell, &id))
}

/// `drift-<name>-<date>.json`, as the web app names a backup.
fn backup_name(name: &str) -> String {
    let slug: String = name
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(60)
        .collect();
    let slug = if slug.is_empty() { "sessions".into() } else { slug };
    format!("drift-{slug}-{}.json", today())
}

/// Today's date as `YYYY-MM-DD`, in UTC as the web app writes it.
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 86_400) as i64;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

impl Shell {
    pub fn start_rename(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.session(&session_id).map(|session| session.title.clone()) else {
            return;
        };
        self.menus.renaming = Some(session_id);
        self.menus.in_header = false;
        self.menus.rename.update(cx, |input, cx| {
            input.set_value(title, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Edits the open conversation's title where the header shows it.
    pub fn rename_in_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open_session(cx) {
            self.start_rename(id, window, cx);
            self.menus.in_header = self.menus.renaming.is_some();
        }
    }

    /// Ends the edit of a title, keeping what was typed when `save` and it is a new title.
    pub fn finish_rename(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(id) = self.menus.renaming.take() else {
            return;
        };
        let title = self.menus.rename.read(cx).value().trim().to_string();
        let changed = self.session(&id).is_some_and(|session| session.title != title);
        if save && changed && !title.is_empty() {
            let client = self.client.clone();
            cx.spawn(async move |this, cx| {
                if let Err(error) = client.rename(&id, title).await {
                    this.update(cx, |this, cx| this.fail(&error, cx)).ok();
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// Writes the conversations, with their subagents, to a backup file the user places.
    pub fn back_up(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let name = match ids.as_slice() {
            [id] => self
                .session(id)
                .map_or_else(String::new, |session| session.title.clone()),
            _ => String::new(),
        };
        self.write_backup(ids, name, window, cx);
    }

    fn write_backup(&mut self, ids: Vec<String>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let place = cx.prompt_for_new_path(&home(), Some(&backup_name(&name)));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = place.await else {
                return;
            };
            let written = match client.export(ids).await {
                Ok(backup) => serde_json::to_vec(&backup)
                    .map_err(|error| error.to_string())
                    .and_then(|json| std::fs::write(&path, json).map_err(|error| error.to_string())),
                Err(error) => Err(error.to_string()),
            };
            this.update(cx, |this, cx| match written {
                Ok(()) => this.inform(
                    t_with("drift.backup.saved", &[("path", &path.display().to_string())]),
                    cx,
                ),
                Err(why) => this.fail_with(why, cx),
            })
            .ok();
        })
        .detach();
    }

    fn back_up_workspace(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let name = self
            .workspaces
            .iter()
            .find(|entry| entry.info.id == workspace_id)
            .map_or_else(String::new, |entry| entry.info.name.clone());
        cx.spawn_in(window, async move |this, cx| {
            let listed = client.every_session(&workspace_id).await;
            this.update_in(cx, |this, window, cx| match listed {
                Ok(sessions) => this.write_backup(
                    sessions.into_iter().map(|session| session.id).collect(),
                    name,
                    window,
                    cx,
                ),
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Restores a backup file into a workspace; conversations already there are left as they are.
    fn import_into(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let name = self
            .workspaces
            .iter()
            .find(|entry| entry.info.id == workspace_id)
            .map_or_else(String::new, |entry| entry.info.name.clone());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let read = paths.first().and_then(|path| std::fs::read(path).ok());
            let Some(backup) = read.and_then(|bytes| serde_json::from_slice::<Backup>(&bytes).ok()) else {
                this.update(cx, |this, cx| this.fail_with(t("drift.backup.unreadable").into(), cx))
                    .ok();
                return;
            };
            this.update(cx, |this, cx| {
                this.inform(t_with("drift.backup.importing", &[("workspace", &name)]), cx)
            })
            .ok();
            let restored = client.import(&workspace_id, backup).await;
            this.update(cx, |this, cx| match restored {
                Ok(restored) => {
                    let (imported, skipped) = (restored.imported.len().to_string(), restored.skipped.len().to_string());
                    let said = t_with(
                        "drift.backup.imported",
                        &[("imported", &imported), ("skipped", &skipped)],
                    );
                    this.inform(said, cx);
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    fn move_session(&mut self, session_id: String, workspace_id: String, cx: &mut Context<Self>) {
        let name = self
            .workspaces
            .iter()
            .find(|entry| entry.info.id == workspace_id)
            .map_or_else(String::new, |entry| entry.info.name.clone());
        self.inform(t_with("drift.sidebar.movingSession", &[("workspace", &name)]), cx);
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let moved = client.move_session(&session_id, &workspace_id).await;
            this.update(cx, |this, cx| match moved {
                Ok(moved) => {
                    if this.open_session(cx).is_some_and(|open| moved.moved.contains(&open)) {
                        this.selected_workspace = Some(workspace_id);
                    }
                    this.notice = None;
                    cx.notify();
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Points a workspace at another folder; refused while one of its conversations runs, or when another
    /// workspace already holds that folder.
    fn retarget_workspace(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self
            .workspaces
            .iter()
            .find(|entry| entry.info.id == workspace_id)
            .is_some_and(|entry| entry.sessions.iter().any(|session| self.running.contains(&session.id)));
        if busy {
            return self.fail_with(t("drift.session.moveRunning").into(), cx);
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) else {
                return;
            };
            this.update(cx, |this, cx| {
                let fold = |path: &str| path.replace('\\', "/").trim_end_matches('/').to_lowercase();
                let clash = this
                    .workspaces
                    .iter()
                    .find(|entry| entry.info.id != workspace_id && fold(&entry.info.path) == fold(&path));
                if let Some(clash) = clash {
                    let said = t_with(
                        "drift.sidebar.pathAlreadySaved",
                        &[("path", &path), ("workspace", &clash.info.name)],
                    );
                    return this.fail_with(said, cx);
                }
                let patch = WorkspacePatch {
                    path: Some(path),
                    ..Default::default()
                };
                this.patch_workspace(workspace_id, patch, cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn patch_workspace(&mut self, workspace_id: String, patch: WorkspacePatch, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.edit_workspace(&workspace_id, &patch).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }

    pub(crate) fn edit_workspace(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.workspaces.iter().find(|entry| entry.info.id == workspace_id) else {
            return;
        };
        let modal = Modal::EditWorkspace {
            id: workspace_id,
            path: entry.info.path.clone(),
            icon: entry.info.icon.clone(),
            preview: None,
        };
        let name = entry.info.name.clone();
        self.open_modal(modal, Some(name), window, cx);
    }

    /// Asks for an image file for the workspace being edited; a file too big is said and left out.
    pub fn pick_workspace_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let icon = icon_url(&path);
            this.update(cx, |this, cx| match icon {
                Ok(url) => this.set_modal_icon(url, cx),
                Err(why) => this.fail_with(why, cx),
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn ask_remove_workspace(&mut self, workspace_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.workspaces.iter().find(|entry| entry.info.id == workspace_id) else {
            return;
        };
        let modal = Modal::RemoveWorkspace {
            id: workspace_id,
            name: entry.info.name.clone(),
        };
        self.open_modal(modal, None, window, cx);
    }

    pub fn remove_workspace(&mut self, workspace_id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = client.remove_workspace(&workspace_id).await {
                this.update(cx, |this, cx| this.fail(&error, cx)).ok();
            }
        })
        .detach();
    }
}

/// An image file as a `data:` URL for a workspace icon.
fn icon_url(path: &std::path::Path) -> Result<String, String> {
    use base64::Engine as _;
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let bytes = std::fs::read(path).map_err(|_| t_with("drift.composer.fileReadFailed", &[("filename", &name)]))?;
    let mime = match () {
        _ if bytes.starts_with(b"\x89PNG") => "image/png",
        _ if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "image/webp",
        _ if bytes.starts_with(b"GIF8") => "image/gif",
        _ => return Err(t_with("drift.composer.fileUnsupported", &[("filename", &name)])),
    };
    if bytes.len() > ICON_BYTES {
        let limit = format!("{} KB", ICON_BYTES / 1024);
        let kind = t("drift.attachment.kind.image");
        return Err(t_with(
            "drift.composer.fileTooLarge",
            &[("filename", &name), ("limit", &limit), ("kind", kind)],
        ));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(format!("data:{mime};base64,{data}"))
}

#[cfg(test)]
mod tests {
    use super::backup_name;

    #[test]
    fn a_backup_is_named_after_its_conversation_and_the_day() {
        let name = backup_name("Fix the drift website: so it does!");
        assert!(name.starts_with("drift-Fix-the-drift-website-so-it-does-20"), "{name}");
        assert!(name.ends_with(".json"));
        assert!(backup_name("").starts_with("drift-sessions-"));
    }
}
