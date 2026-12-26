//! Whose Drift the window shows: this computer's, or that of one it is linked with. Each has a [`Shell`] of its own,
//! which goes on while another is shown, so coming back finds everything where it was. A linked computer can have a
//! window to itself instead.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use drift_types::remote::Computer;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FontWeight, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, SystemNotificationResponse, Task, WeakEntity, Window, WindowBounds, WindowOptions, div,
    point, prelude::FluentBuilder as _, svg,
};

use super::linking::Linking;
use super::remote::Remote;
use super::{Host, computers};
use crate::app::Shell;
use crate::computers::{Computers, Said};
use crate::design::{color, control, corner_px, icon_px, px, text_px};
use crate::engine::Client;
use crate::i18n::t;
use crate::modal::Modal;

/// How often the tabs ask which linked computers answer.
const ONLINE_EVERY: Duration = Duration::from_secs(60);

/// The linked computer whose Drift a [`Shell`] is; this computer's has none.
#[derive(Clone)]
pub struct Far {
    pub id: String,
    pub name: String,
}

/// What a [`Shell`] knows of the switching between computers.
#[derive(Default)]
pub struct Switching {
    pub far: Option<Far>,
    /// The computer being reached.
    opening: Option<String>,
    /// The linked computers that answered last, while the tabs show.
    online: Option<Vec<String>>,
    asking: Option<Task<()>>,
}

/// Every window Drift has, for what finds its way to one from elsewhere.
struct Frames {
    main: AnyWindowHandle,
    frame: WeakEntity<Frame>,
    /// The computers with a window to themselves.
    own: HashMap<String, (AnyWindowHandle, WeakEntity<Shell>)>,
    /// The one used last, whose look the next one used takes.
    last: WeakEntity<Shell>,
    data_dir: PathBuf,
    /// Letting others in, which is this computer's whichever one shows.
    remote: Remote,
    _closed: Subscription,
}

impl Global for Frames {}

/// The main window's content.
pub struct Frame {
    home: Entity<Shell>,
    away: Vec<(String, Entity<Shell>)>,
    /// The linked computer shown; none is this one.
    shown: Option<String>,
    _active: Subscription,
}

/// Puts this computer's Drift in the main window, with room for the others'.
pub fn framed(home: Entity<Shell>, args: &crate::Args, window: &mut Window, cx: &mut App) -> Entity<Frame> {
    let last = home.downgrade();
    let remote = home.read(cx).host.remote.clone();
    let frame = cx.new(|cx| Frame {
        home,
        away: Vec::new(),
        shown: None,
        _active: cx.observe_window_activation(window, |frame: &mut Frame, window, cx| {
            if window.is_window_active() {
                frame.now().clone().update(cx, Shell::take_look);
            }
        }),
    });
    let main = window.window_handle();
    let closed = cx.on_window_closed(move |cx, closed| {
        if closed == main.window_id() {
            return cx.quit();
        }
        cx.global_mut::<Frames>()
            .own
            .retain(|_, (window, _)| window.window_id() != closed);
    });
    cx.set_global(Frames {
        main,
        frame: frame.downgrade(),
        own: HashMap::new(),
        last,
        data_dir: args.data_dir.clone(),
        remote,
        _closed: closed,
    });
    cx.on_system_notification_response(answered);
    frame
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.now().clone()
    }
}

impl Frame {
    fn at(&self, id: Option<&str>) -> Option<&Entity<Shell>> {
        match id {
            None => Some(&self.home),
            Some(id) => self.away.iter().find(|(away, _)| away == id).map(|(_, shell)| shell),
        }
    }

    fn now(&self) -> &Entity<Shell> {
        self.at(self.shown.as_deref()).unwrap_or(&self.home)
    }

    /// Shows a computer, starting its Drift the first time.
    fn show(&mut self, far: Option<Far>, window: &mut Window, cx: &mut Context<Self>) {
        let id = far.as_ref().map(|far| far.id.clone());
        window.set_window_title(&title(far.as_ref()));
        if let Some(far) = far.filter(|far| self.at(Some(&far.id)).is_none()) {
            let id = far.id.clone();
            self.away.push((id, shell_of(far, window, cx)));
        }
        self.shown = id;
        self.now().clone().update(cx, |shell, cx| {
            shell.take_look(cx);
            shell.rest(window, cx);
        });
        cx.notify();
    }
}

fn title(far: Option<&Far>) -> String {
    far.map_or_else(|| "Drift".into(), |far| format!("{} - Drift", far.name))
}

/// The Drift of a linked computer, drawn in `window`.
fn shell_of(far: Far, window: &mut Window, cx: &mut App) -> Entity<Shell> {
    let frames = cx.global::<Frames>();
    let (data_dir, remote) = (frames.data_dir.clone(), frames.remote.clone());
    let args = crate::Args {
        computer: Some(far.id.clone()),
        ..crate::Args::new(data_dir)
    };
    let client: Client = computers::client(&far.id);
    cx.new(|cx| {
        let host = Host {
            remote,
            linking: Linking::new(cx),
            installed: false,
            update: None,
            switching: Switching {
                far: Some(far),
                ..Switching::default()
            },
        };
        let mut shell = Shell::new((client, host), &args, window, cx);
        shell.follow_tabs(cx);
        shell
    })
}

/// Brings a window to the front. One already there is let be, as raising it lifts the Alt key a shortcut may be held
/// with, and a snapshot's stays hidden.
fn raise(window: &Window) {
    if !window.is_window_active() && !cfg!(feature = "snapshot") {
        window.activate_window();
    }
}

/// Shows a computer that was reached, in its own window when it has one or is to have one.
fn show(far: Option<Far>, own: bool, cx: &mut App) {
    let frames = cx.global::<Frames>();
    let (main, frame) = (frames.main, frames.frame.clone());
    let window = far
        .as_ref()
        .and_then(|far| frames.own.get(&far.id))
        .map(|(window, _)| *window);
    if let Some(window) = window {
        window.update(cx, |_, window, _| raise(window)).ok();
        return;
    }
    if let (Some(far), true) = (far.clone(), own) {
        return open_window(far, cx);
    }
    main.update(cx, |_, window, cx| {
        raise(window);
        frame.update(cx, |frame, cx| frame.show(far, window, cx)).ok();
    })
    .ok();
}

/// Gives a computer a window to itself, a little below the main one, which goes back to this computer.
fn open_window(far: Far, cx: &mut App) {
    let frames = cx.global::<Frames>();
    let (main, frame) = (frames.main, frames.frame.clone());
    let beside = main.update(cx, |_, window, cx| {
        frame
            .update(cx, |frame, cx| {
                if frame.shown.as_ref() == Some(&far.id) {
                    frame.show(None, window, cx);
                }
                frame.away.retain(|(id, _)| *id != far.id);
            })
            .ok();
        let spot = window.window_bounds().get_bounds();
        let shift = gpui_kit::px(32.);
        Bounds::new(spot.origin + point(shift, shift), spot.size)
    });
    let options = WindowOptions {
        show: !cfg!(feature = "snapshot"),
        ..super::window_options(title(Some(&far)), beside.ok().map(WindowBounds::Windowed))
    };
    let id = far.id.clone();
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let shell = shell_of(far, window, cx);
        shell.update(cx, |shell, cx| {
            shell.take_look(cx);
            shell.rest(window, cx);
            let active = cx.observe_window_activation(window, |shell, window, cx| {
                if window.is_window_active() {
                    shell.take_look(cx);
                }
            });
            shell.subscriptions.push(active);
        });
        shell
    });
    cx.spawn(async move |cx| match opened.await {
        Ok((window, shell)) => cx.update(|cx| {
            let own = &mut cx.global_mut::<Frames>().own;
            own.insert(id, (window, shell.downgrade()));
        }),
        Err(error) => eprintln!("drift: a window did not open: {error}"),
    })
    .detach();
}

/// Closes everything of a computer no longer linked.
fn drop_computer(id: &str, cx: &mut App) {
    let frames = cx.global_mut::<Frames>();
    let (main, frame, own) = (frames.main, frames.frame.clone(), frames.own.remove(id));
    if let Some((window, _)) = own {
        window.update(cx, |_, window, _| window.remove_window()).ok();
    }
    main.update(cx, |_, window, cx| {
        frame
            .update(cx, |frame, cx| {
                if frame.shown.as_deref() == Some(id) {
                    frame.show(None, window, cx);
                }
                frame.away.retain(|(away, _)| away != id);
            })
            .ok();
    })
    .ok();
}

/// Marks a notification with the computer it is of; the conversation comes after.
fn tag(far: Option<&Far>, session: &str) -> SharedString {
    format!("{}|{session}", far.map_or("", |far| far.id.as_str())).into()
}

/// Opens a notification's conversation when it is clicked, in front of whatever covered it, or answers the permission
/// it asked for.
fn answered(response: SystemNotificationResponse, cx: &mut App) {
    let Some((id, session)) = response.tag.split_once('|') else {
        return;
    };
    let id = (!id.is_empty()).then_some(id);
    let frames = cx.global::<Frames>();
    let own = id.and_then(|id| frames.own.get(id));
    let own = own.and_then(|(window, shell)| Some((*window, shell.upgrade()?)));
    let (main, frame) = (frames.main, frames.frame.upgrade());
    let kept = || Some((main, frame.as_ref()?.read(cx).at(id)?.clone()));
    let Some((window, shell)) = own.or_else(kept) else {
        return;
    };
    if let Some((answer, request)) = response.action_id.as_deref().and_then(|id| id.split_once(' ')) {
        return shell.update(cx, |shell, cx| {
            shell.answer_from_notification(request, answer == "allow", cx)
        });
    }
    let far = shell.read(cx).host.switching.far.clone();
    show(far, false, cx);
    window
        .update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.uncover(cx);
                shell.open(Some(session.to_string()), window, cx);
            });
        })
        .ok();
}

/// Tells the user through the system.
pub fn notify(host: &Host, mut notification: gpui_kit::SystemNotification, cx: &Context<Shell>) {
    notification.tag = tag(host.switching.far.as_ref(), &notification.tag);
    cx.show_system_notification(notification);
}

/// Takes back what the system still lists of a conversation.
pub fn unnotify(host: &Host, session: &str, cx: &Context<Shell>) {
    cx.dismiss_system_notification(&tag(host.switching.far.as_ref(), session))
        .detach();
}

impl Host {
    /// The engine is another computer's, so its files are not here.
    pub fn elsewhere(&self) -> bool {
        self.switching.far.is_some()
    }
}

impl Shell {
    /// Takes the look of the Drift used before this one, as each keeps its own preferences.
    fn take_look(&mut self, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let last = std::mem::replace(&mut cx.global_mut::<Frames>().last, me.clone());
        if last == me {
            return;
        }
        if let Some(last) = last.upgrade() {
            let last = last.read(cx);
            let (prefs, theme) = (last.prefs.clone(), last.theme.clone());
            self.take_prefs(&prefs, theme, cx);
        }
    }

    /// Reaches a linked computer and shows its Drift, or this computer's for none; `own` gives it its own window.
    pub fn show_computer(&mut self, id: Option<String>, own: bool, cx: &mut Context<Self>) {
        if self.host.switching.opening.is_some() {
            return;
        }
        let Some(id) = id else {
            return cx.defer(|cx| show(None, false, cx));
        };
        let known = computers::known().0.into_iter().find(|computer| computer.id == id);
        let Some(Computer { name, .. }) = known else { return };
        self.host.switching.opening = Some(id.clone());
        let reached = computers::choose(id.clone());
        cx.spawn(async move |this, cx| {
            let reached = reached.await;
            this.update(cx, |shell, cx| {
                shell.host.switching.opening = None;
                match reached {
                    Ok(()) => cx.defer(move |cx| show(Some(Far { id, name }), own, cx)),
                    Err(error) => shell.fail_with(format!("{}: {error}", t("drift.computers.openFailed")), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// This computer, then the linked ones in the menu's order.
    fn order() -> Vec<Option<String>> {
        let linked = computers::known().0.into_iter().map(|computer| Some(computer.id));
        std::iter::once(None).chain(linked).collect()
    }

    /// Shows the computer `by` places on from this one.
    pub fn step_computer(&mut self, by: isize, cx: &mut Context<Self>) {
        let order = Self::order();
        let here = self.host.switching.far.as_ref().map(|far| far.id.clone());
        let at = order.iter().position(|id| *id == here).unwrap_or_default();
        let next = (at as isize + by).rem_euclid(order.len() as isize) as usize;
        if next != at {
            self.show_computer(order[next].clone(), false, cx);
        }
    }

    /// Shows the computer at `place` in the menu, this one being the first; whether there is one.
    pub fn nth_computer(&mut self, place: usize, cx: &mut Context<Self>) -> bool {
        let order = Self::order();
        let there = place.checked_sub(1).and_then(|at| order.get(at));
        if let Some(id) = there {
            self.show_computer(id.clone(), false, cx);
        }
        there.is_some()
    }

    /// Opens the dialog that links computers and lets them go.
    pub fn manage_computers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let computers = cx.new(|cx| Computers::new(None, window, cx));
        let heard = cx.subscribe(&computers, |shell, _, said: &Said, cx| match said {
            Said::Chosen(id) => {
                shell.close_modal(cx);
                shell.show_computer(Some(id.clone()), false, cx);
            }
            Said::Forgotten(id) => {
                let id = id.clone();
                cx.defer(move |cx| drop_computer(&id, cx));
            }
        });
        self.open_modal(
            Modal::Computers {
                computers,
                _heard: heard,
            },
            None,
            window,
            cx,
        );
    }

    /// Signs this computer out of the one it is showing.
    pub fn leave_computer(&mut self, cx: &mut Context<Self>) {
        let Some(far) = self.host.switching.far.clone() else {
            return;
        };
        let forgotten = computers::forget(far.id.clone());
        cx.spawn(async move |_, cx| {
            forgotten.await.ok();
            cx.update(|cx| drop_computer(&far.id, cx));
        })
        .detach();
    }

    fn set_tabs(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Err(error) = computers::set_tabs(on) {
            self.fail_with(error, cx);
        }
        self.follow_tabs(cx);
        cx.notify();
    }

    /// Asks which linked computers answer, now and then, for as long as the tabs show.
    pub fn follow_tabs(&mut self, cx: &mut Context<Self>) {
        self.host.switching.asking = computers::known().1.then(|| {
            cx.spawn(async move |this, cx| {
                while computers::known().1 {
                    let online = computers::online().await.ok();
                    let told = this.update(cx, |shell, cx| {
                        if shell.host.switching.online != online {
                            shell.host.switching.online = online;
                            cx.notify();
                        }
                    });
                    if told.is_err() {
                        return;
                    }
                    cx.background_executor().timer(ONLINE_EVERY).await;
                }
            })
        });
    }
}

/// The shortcut that shows the computer at `place` in the menu; none past 9.
fn shortcut(place: usize) -> Option<String> {
    (place <= 9).then(|| crate::keybinds::written(&format!("ctrl+alt+{place}")))
}

/// The sidebar's heading: the computer shown, and a menu to show another.
pub fn heading(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let switching = &shell.host.switching;
    let name = match (&switching.opening, &switching.far) {
        (Some(_), _) => t("drift.app.connecting").to_string(),
        (None, Some(far)) => far.name.clone(),
        (None, None) => t("drift.computers.thisPc").to_string(),
    };
    let here = switching.far.as_ref().map(|far| far.id.clone());
    let shell = cx.weak_entity();
    let button = Button::new("computers")
        .ghost()
        .xsmall()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .text_size(text_px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color::ink_faint())
                .child(
                    svg()
                        .path(crate::mascot::LOGO)
                        .size(icon_px(16.))
                        .flex_shrink_0()
                        .text_color(color::ink_faint()),
                )
                .child(div().min_w_0().truncate().child(name)),
        )
        .dropdown_caret(true)
        .tooltip(t("drift.computers.switch"))
        .dropdown_menu(move |menu, window, cx| choices(menu, &shell, here.as_deref(), window, cx));
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .ml(px(-6.))
        .text_color(color::ink_faint())
        .child(div().min_w_0().occlude().child(button))
        .into_any_element()
}

fn choices(
    menu: PopupMenu,
    shell: &WeakEntity<Shell>,
    here: Option<&str>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (known, tabs) = computers::known();
    let act = |act: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
        let shell = shell.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| act(shell, window, cx)).ok();
        }
    };
    let mut menu = menu.min_w(px(240.)).item(choice(None, 1, here, shell));
    for (at, computer) in known.iter().enumerate() {
        menu = menu.item(choice(Some(computer), at + 2, here, shell));
    }
    menu = menu.separator();
    if !known.is_empty() {
        let shell = shell.clone();
        menu = menu
            .submenu(t("drift.computers.newWindow"), window, cx, move |menu, _, _| {
                known.iter().fold(menu, |menu, computer| {
                    let (shell, id) = (shell.clone(), computer.id.clone());
                    menu.item(PopupMenuItem::new(computer.name.clone()).on_click(move |_, _, cx| {
                        shell
                            .update(cx, |shell, cx| shell.show_computer(Some(id.clone()), true, cx))
                            .ok();
                    }))
                })
            })
            .item(
                PopupMenuItem::new(t("drift.computers.tabs"))
                    .checked(tabs)
                    .on_click(act(|shell, _, cx| shell.set_tabs(!computers::known().1, cx))),
            );
    }
    menu.item(PopupMenuItem::new(t("drift.computers.manage")).on_click(act(Shell::manage_computers)))
}

/// A computer in the menu, with the shortcut that shows it.
fn choice(computer: Option<&Computer>, place: usize, here: Option<&str>, shell: &WeakEntity<Shell>) -> PopupMenuItem {
    let id = computer.map(|computer| computer.id.clone());
    let name = computer.map_or_else(
        || t("drift.computers.thisPc").to_string(),
        |computer| computer.name.clone(),
    );
    let (shell, chosen) = (shell.clone(), id.as_deref() == here);
    PopupMenuItem::element(move |_, _| {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(div().min_w_0().truncate().child(name.clone()))
            .children(
                shortcut(place).map(|keys| div().text_size(text_px(11.)).text_color(color::ink_faint()).child(keys)),
            )
    })
    .checked(chosen)
    .on_click(move |_, _, cx| {
        if !chosen {
            shell
                .update(cx, |shell, cx| shell.show_computer(id.clone(), false, cx))
                .ok();
        }
    })
}

/// Each computer as a tab, where the user chose that.
pub fn tabs(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let (known, tabs) = computers::known();
    if !tabs || known.is_empty() {
        return None;
    }
    let switching = &shell.host.switching;
    let here = switching.far.as_ref().map(|far| far.id.as_str());
    let tab = |id: Option<String>, name: String| {
        let chosen = id.as_deref() == here;
        let away = matches!((&id, &switching.online), (Some(id), Some(online)) if !online.contains(id));
        let tab = div()
            .id(SharedString::from(format!(
                "computer-tab-{}",
                id.as_deref().unwrap_or_default()
            )))
            .min_w_0()
            .max_w(px(140.))
            .px(px(8.))
            .py(px(3.))
            .rounded(corner_px(6.))
            .text_size(text_px(12.))
            .text_color(color::ink_muted())
            .cursor_pointer()
            .hover(|tab| tab.bg(color::hover()))
            .when(chosen, |tab| tab.bg(color::selected()).text_color(color::ink()))
            .when(away, |tab| tab.opacity(0.5))
            .on_click(cx.listener(move |shell, _, _, cx| {
                if !chosen {
                    shell.show_computer(id.clone(), false, cx);
                }
            }))
            .child(div().truncate().child(name));
        match away {
            true => control::hinted(tab, t("drift.computers.offline")),
            false => tab,
        }
    };
    let mut row = vec![tab(None, t("drift.computers.thisPc").to_string())];
    row.extend(known.into_iter().map(|computer| tab(Some(computer.id), computer.name)));
    let row = div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .gap(px(4.))
        .px(px(12.))
        .pb(px(8.))
        .children(row);
    Some(row.into_any_element())
}
