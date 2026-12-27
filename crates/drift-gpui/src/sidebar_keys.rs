//! The sidebar from the keyboard: arrows walk its workspaces and conversations, Left and Right fold and open a
//! workspace, Enter opens a conversation, F2 renames it, Delete archives it, and Escape goes back to the composer.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
    Bounds, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, PlatformInput, ScrollHandle,
    Subscription, Window,
};

use crate::app::Shell;

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Workspace(String),
    Session(String),
}

pub struct SidebarKeys {
    pub focus: FocusHandle,
    /// The row the keyboard is on, while the sidebar has it.
    pub at: Option<Place>,
    pub list: ScrollHandle,
    /// The list is to scroll to the row the keyboard is on as it is next drawn.
    pub reveal: Rc<Cell<bool>>,
    /// Where that row was drawn last.
    pub ring: Rc<Cell<Bounds<Pixels>>>,
    _blur: Subscription,
}

impl SidebarKeys {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let focus = cx.focus_handle();
        let blur = cx.on_blur(&focus, window, |shell, _, cx| {
            shell.sidebar_keys.at = None;
            cx.notify();
        });
        Self {
            focus,
            at: None,
            list: ScrollHandle::new(),
            reveal: Rc::default(),
            ring: Rc::default(),
            _blur: blur,
        }
    }

    fn go(&mut self, place: Option<Place>) {
        self.at = place;
        self.reveal.set(true);
    }
}

/// Scrolls `list` just far enough to show a row drawn at `row`; whether it had to.
pub fn show_row(list: &ScrollHandle, row: Bounds<Pixels>) -> bool {
    let view = list.bounds();
    let mut offset = list.offset();
    if row.top() < view.top() {
        offset.y += view.top() - row.top();
    } else if row.bottom() > view.bottom() {
        offset.y -= row.bottom() - view.bottom();
    } else {
        return false;
    }
    list.set_offset(offset);
    true
}

/// A workspace as its rows sit in the list: its id, whether it is folded, and the conversations listed under it.
struct Block<'a> {
    id: &'a str,
    folded: bool,
    sessions: Vec<&'a str>,
}

/// What a key does from the row the keyboard is on.
#[derive(Debug, PartialEq)]
enum Step {
    To(Place),
    /// Folds a workspace, or opens it.
    Fold(String),
    Stay,
}

fn step(key: &str, blocks: &[Block], at: &Place) -> Option<Step> {
    let rows: Vec<Place> = blocks
        .iter()
        .flat_map(|block| {
            let sessions = block.sessions.iter().filter(|_| !block.folded);
            std::iter::once(Place::Workspace(block.id.to_string()))
                .chain(sessions.map(|id| Place::Session(id.to_string())))
        })
        .collect();
    let now = rows.iter().position(|row| row == at).unwrap_or(0);
    let to = |at: Option<usize>| at.and_then(|at| rows.get(at)).cloned().map_or(Step::Stay, Step::To);
    Some(match (key, at) {
        ("down", _) => to(Some(now + 1)),
        ("up", _) => to(now.checked_sub(1)),
        ("home", _) => to(Some(0)),
        ("end", _) => to(rows.len().checked_sub(1)),
        ("left", Place::Session(id)) => blocks
            .iter()
            .find(|block| block.sessions.contains(&id.as_str()))
            .map_or(Step::Stay, |block| Step::To(Place::Workspace(block.id.to_string()))),
        ("right", Place::Session(_)) => Step::Stay,
        ("left" | "right", Place::Workspace(id)) => {
            let folded = blocks.iter().any(|block| block.id == id && block.folded);
            match (key == "right", folded) {
                (true, true) | (false, false) => Step::Fold(id.clone()),
                (true, false) => to(Some(now + 1)),
                (false, true) => Step::Stay,
            }
        }
        _ => return None,
    })
}

impl Shell {
    pub fn focus_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefs.sidebar_hidden {
            self.toggle_sidebar(window, cx);
        }
        let open = self.open_session(cx).filter(|open| {
            self.blocks()
                .iter()
                .any(|block| block.sessions.contains(&open.as_str()))
        });
        let first = self.workspaces.first().map(|entry| entry.info.id.clone());
        self.sidebar_keys
            .go(open.map(Place::Session).or(first.map(Place::Workspace)));
        let focus = self.sidebar_keys.focus.clone();
        // The list may only be drawn from the next frame on.
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
    }

    fn blocks(&self) -> Vec<Block<'_>> {
        self.workspaces
            .iter()
            .map(|entry| Block {
                id: &entry.info.id,
                folded: self.prefs.collapsed.contains(&entry.info.id),
                sessions: entry
                    .sessions
                    .iter()
                    .take(entry.shown)
                    .map(|session| session.id.as_str())
                    .collect(),
            })
            .collect()
    }

    /// The menu of the row the keyboard is on, opened as a right click on it does.
    fn open_row_menu(&self, window: &Window, cx: &mut Context<Self>) {
        let press = MouseDownEvent {
            button: MouseButton::Right,
            position: self.sidebar_keys.ring.get().center(),
            click_count: 1,
            ..Default::default()
        };
        window.defer(cx, move |window, cx| {
            window.dispatch_event(PlatformInput::MouseDown(press), cx);
        });
    }

    pub fn sidebar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.key == "f10" && keys.modifiers.shift && self.sidebar_keys.at.is_some() {
            cx.stop_propagation();
            return self.open_row_menu(window, cx);
        }
        if keys.modifiers.modified() {
            return;
        }
        let Some(at) = self.sidebar_keys.at.clone() else {
            return;
        };
        match step(&keys.key, &self.blocks(), &at) {
            Some(Step::To(place)) => {
                self.sidebar_keys.go(Some(place));
            }
            Some(Step::Fold(id)) => self.toggle_collapsed(&id, cx),
            Some(Step::Stay) => {}
            None => match (keys.key.as_str(), at) {
                ("escape", _) => self.composer.update(cx, |composer, cx| composer.focus(window, cx)),
                ("enter" | "space", Place::Session(id)) => self.open(Some(id), window, cx),
                ("enter" | "space", Place::Workspace(id)) => self.toggle_collapsed(&id, cx),
                ("f2", Place::Session(id)) => self.start_rename(id, window, cx),
                ("delete", Place::Session(id)) => {
                    let next = step("down", &self.blocks(), &Place::Session(id.clone()));
                    self.archive(id, window, cx);
                    self.sidebar_keys.focus.focus(window, cx);
                    if let Some(Step::To(place)) = next {
                        self.sidebar_keys.go(Some(place));
                    }
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks() -> Vec<Block<'static>> {
        vec![
            Block {
                id: "a",
                folded: false,
                sessions: vec!["1", "2"],
            },
            Block {
                id: "b",
                folded: true,
                sessions: vec!["3"],
            },
        ]
    }

    fn workspace(id: &str) -> Place {
        Place::Workspace(id.into())
    }

    fn session(id: &str) -> Place {
        Place::Session(id.into())
    }

    #[test]
    fn arrows_walk_what_is_listed() {
        let blocks = blocks();
        assert_eq!(step("down", &blocks, &session("2")), Some(Step::To(workspace("b"))));
        assert_eq!(step("down", &blocks, &workspace("b")), Some(Step::Stay));
        assert_eq!(step("up", &blocks, &session("1")), Some(Step::To(workspace("a"))));
        assert_eq!(step("end", &blocks, &session("1")), Some(Step::To(workspace("b"))));
        assert_eq!(step("x", &blocks, &session("1")), None);
    }

    #[test]
    fn left_and_right_fold_and_open() {
        let blocks = blocks();
        assert_eq!(step("left", &blocks, &session("2")), Some(Step::To(workspace("a"))));
        assert_eq!(step("left", &blocks, &workspace("a")), Some(Step::Fold("a".into())));
        assert_eq!(step("right", &blocks, &workspace("a")), Some(Step::To(session("1"))));
        assert_eq!(step("right", &blocks, &workspace("b")), Some(Step::Fold("b".into())));
        assert_eq!(step("left", &blocks, &workspace("b")), Some(Step::Stay));
    }
}
