//! Moving between conversations and workspaces from the keyboard.

use std::collections::HashMap;

use gpui_kit::{Context, Window};

use crate::app::Shell;
use crate::design::motion;

/// How many visits are remembered.
const LIMIT: usize = 100;

/// Conversations in the order they were opened, walked back and forward like a browser's history.
#[derive(Default)]
pub struct Visits {
    seen: Vec<String>,
    at: usize,
    /// The conversation last open in each workspace.
    last: HashMap<String, String>,
}

impl Visits {
    pub fn visit(&mut self, session: &str, workspace: Option<&str>) {
        if let Some(workspace) = workspace {
            self.last.insert(workspace.to_string(), session.to_string());
        }
        if self.seen.get(self.at).is_some_and(|open| open == session) {
            return;
        }
        self.seen.truncate(self.at + 1);
        self.seen.push(session.to_string());
        if self.seen.len() > LIMIT {
            self.seen.remove(0);
        }
        self.at = self.seen.len() - 1;
    }

    /// The nearest visit before or after this one that `live` still accepts, which becomes this one.
    fn step(&mut self, forward: bool, live: impl Fn(&str) -> bool) -> Option<String> {
        let found = match forward {
            true => (self.at + 1..self.seen.len()).find(|&at| live(&self.seen[at])),
            false => (0..self.at.min(self.seen.len())).rev().find(|&at| live(&self.seen[at])),
        }?;
        self.at = found;
        Some(self.seen[found].clone())
    }
}

/// The item one step from `at`, round either end; from nowhere, the first going forward or the last going back.
fn around<T>(items: &[T], at: Option<usize>, forward: bool) -> Option<&T> {
    let count = items.len();
    let next = match (at, forward) {
        (None, true) => 0,
        (None, false) => count.checked_sub(1)?,
        (Some(at), true) => (at + 1) % count.max(1),
        (Some(at), false) => (at + count.checked_sub(1)?) % count,
    };
    items.get(next)
}

impl Shell {
    /// The conversations the sidebar lists now, each with its workspace.
    fn listed_sessions(&self) -> Vec<(String, String)> {
        self.workspaces
            .iter()
            .filter(|entry| !self.prefs.collapsed.contains(&entry.info.id))
            .flat_map(|entry| {
                let sessions = entry.sessions.iter().take(entry.shown);
                sessions.map(|session| (entry.info.id.clone(), session.id.clone()))
            })
            .collect()
    }

    /// Opens the conversation above or below this one in the sidebar.
    pub fn step_session(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut rows = self.listed_sessions();
        let open = self.open_session(cx);
        let at = rows.iter().position(|(_, session)| Some(session) == open.as_ref());
        if at.is_none() {
            let here = |(workspace, _): &(String, String)| self.selected_workspace.as_ref() == Some(workspace);
            if rows.iter().any(here) {
                rows.retain(here);
            }
        }
        if let Some((_, session)) = around(&rows, at, forward) {
            self.open(Some(session.clone()), window, cx);
        }
    }

    /// Goes to the next workspace, where the user left it.
    pub fn step_workspace(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let at = self
            .workspaces
            .iter()
            .position(|entry| Some(&entry.info.id) == self.selected_workspace.as_ref());
        let Some(next) = around(&self.workspaces, at, forward) else {
            return;
        };
        let id = next.info.id.clone();
        self.go_to_workspace(&id, window, cx);
    }

    /// Opens a workspace where the user left it, or at its newest conversation.
    pub fn go_to_workspace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.workspaces.iter().find(|entry| entry.info.id == id) else {
            return;
        };
        let left = self
            .visits
            .last
            .get(id)
            .filter(|last| next.sessions.iter().any(|session| &session.id == *last));
        match left
            .or_else(|| next.sessions.first().map(|session| &session.id))
            .cloned()
        {
            Some(session) => self.open(Some(session), window, cx),
            None => self.new_chat(id.to_string(), window, cx),
        }
    }

    /// Opens the conversation that was open before this one, or the one gone back from.
    pub fn revisit(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut visits = std::mem::take(&mut self.visits);
        let session = visits.step(forward, |id| self.session(id).is_some());
        self.visits = visits;
        if session.is_some() {
            self.open(session, window, cx);
        }
    }

    /// Ctrl and a digit: the conversation at that place in the workspace, 9 being the last.
    pub fn open_nth(&mut self, digit: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.selected_workspace.as_ref();
        let Some(entry) = self.workspaces.iter().find(|entry| Some(&entry.info.id) == id) else {
            return;
        };
        let session = match digit {
            9 => entry.sessions.last(),
            _ => entry.sessions.get(digit - 1),
        };
        if let Some(id) = session.map(|session| session.id.clone()) {
            self.open(Some(id), window, cx);
        }
    }

    /// Clears the chat for a new conversation in the workspace on show.
    pub fn new_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_workspace.is_some() {
            self.open(None, window, cx);
        }
    }

    pub fn archive_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open_session(cx) {
            self.archive(id, window, cx);
        }
    }

    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::design::slim() {
            return self.show_drawer(!self.drawer.open(), window, cx);
        }
        self.prefs.update(|prefs| prefs.sidebar_hidden = !prefs.sidebar_hidden);
        self.sidebar_moving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(motion::SWITCHED).await;
            this.update(cx, |this, cx| {
                this.sidebar_moving = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_goes_back_and_forward_past_what_is_gone() {
        let mut visits = Visits::default();
        for session in ["a", "b", "c", "c"] {
            visits.visit(session, None);
        }
        assert_eq!(visits.step(false, |id| id != "b").as_deref(), Some("a"));
        assert_eq!(visits.step(false, |_| true), None);
        assert_eq!(visits.step(true, |_| true).as_deref(), Some("b"));
        visits.visit("d", None);
        assert_eq!(visits.step(true, |_| true), None);
        assert_eq!(visits.seen, ["a", "b", "d"]);
    }

    #[test]
    fn steps_wrap_round_either_end() {
        let items = ["a", "b", "c"];
        assert_eq!(around(&items, Some(2), true), Some(&"a"));
        assert_eq!(around(&items, Some(0), false), Some(&"c"));
        assert_eq!(around(&items, None, false), Some(&"c"));
        assert_eq!(around::<&str>(&[], None, false), None);
        assert_eq!(around::<&str>(&[], None, true), None);
    }
}
