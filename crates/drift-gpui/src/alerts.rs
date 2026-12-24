//! Alerts: a sound, and a system notification while the window is not in front, when a conversation finishes,
//! fails, or waits on the user.

use std::collections::HashMap;

use drift_types::event::{Event, SessionStatus};
use drift_types::session::{Message, MessageStatus, Role};
use gpui_kit::{Context, SystemNotification, Task, Window};

use crate::app::Shell;
use crate::i18n::{t, t_with};
use crate::prefs::Alert;
use crate::sound;

/// What an alert is about; each has its own switch and sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Agent,
    Permissions,
    Errors,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Agent, Self::Permissions, Self::Errors];

    /// Its part of the settings' keys.
    pub fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Permissions => "permissions",
            Self::Errors => "errors",
        }
    }
}

/// How a turn's last reply ended, when not well.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ending {
    /// The user stopped it, so there is nothing to tell them.
    Stopped,
    Failed(String),
}

#[derive(Default)]
pub struct Alerts {
    endings: HashMap<String, Ending>,
    /// The sound playing now; the next one cuts it off.
    playing: Option<Task<()>>,
}

/// Something to tell the user about a conversation.
#[derive(Debug, PartialEq, Eq)]
struct Raised {
    kind: Kind,
    session: String,
    title: &'static str,
    /// What to say under the title; the conversation's own title when `None`.
    body: Option<String>,
}

impl Alerts {
    fn note(&mut self, message: &Message) {
        if message.role != Role::Assistant {
            return;
        }
        let ending = match message.status {
            MessageStatus::Streaming | MessageStatus::Done => None,
            MessageStatus::Aborted => Some(Ending::Stopped),
            MessageStatus::Error | MessageStatus::Paused => {
                Some(Ending::Failed(message.error.clone().unwrap_or_default()))
            }
        };
        match ending {
            Some(ending) => self.endings.insert(message.session_id.clone(), ending),
            None => self.endings.remove(&message.session_id),
        };
    }

    /// What `event` gives the user to hear about; `running` says whether its conversation ran until now.
    fn raise(&mut self, event: &Event, running: bool) -> Option<Raised> {
        match event {
            Event::MessageCreated { message } | Event::MessageUpdated { message } => {
                self.note(message);
                None
            }
            Event::SessionDeleted { session_id } => {
                self.endings.remove(session_id);
                None
            }
            Event::SessionStatusChanged {
                session_id,
                status: SessionStatus::Idle,
            } if running => {
                let (kind, title, body) = match self.endings.remove(session_id) {
                    Some(Ending::Stopped) => return None,
                    Some(Ending::Failed(why)) => (Kind::Errors, "notification.session.error.title", Some(why)),
                    None => (Kind::Agent, "notification.session.responseReady.title", None),
                };
                Some(Raised {
                    kind,
                    session: session_id.clone(),
                    title,
                    body,
                })
            }
            Event::PermissionAsked { request } => Some(Raised {
                kind: Kind::Permissions,
                session: request.session_id.clone(),
                title: "notification.permission.title",
                body: Some(request.ask.title.clone()),
            }),
            Event::QuestionAsked { request } => Some(Raised {
                kind: Kind::Agent,
                session: request.session_id.clone(),
                title: "notification.question.title",
                body: request.questions.first().map(|question| question.header.clone()),
            }),
            _ => None,
        }
    }
}

impl Shell {
    /// Opens a notification's conversation when it is clicked, in front of whatever covered the window.
    pub fn answer_notifications(window: &Window, cx: &mut Context<Self>) {
        let (window, shell) = (window.window_handle(), cx.weak_entity());
        cx.on_system_notification_response(move |response, cx| {
            window
                .update(cx, |_, window, cx| {
                    window.activate_window();
                    shell
                        .update(cx, |shell, cx| shell.open(Some(response.tag.to_string()), window, cx))
                        .ok();
                })
                .ok();
        });
    }

    /// Alerts the user to what `event` says; called before the event changes anything.
    pub fn alert_to(&mut self, event: &Event, cx: &mut Context<Self>) {
        let running =
            matches!(event, Event::SessionStatusChanged { session_id, .. } if self.running.contains(session_id));
        let Some(raised) = self.alerts.raise(event, running) else {
            return;
        };
        let session = self.session(&raised.session);
        let ended = matches!(event, Event::SessionStatusChanged { .. });
        // A subagent's end is its parent's to act on.
        if ended && session.is_some_and(|session| session.parent_id.is_some()) {
            return;
        }
        let thread = session
            .map(|session| session.title.clone())
            .filter(|title| !title.is_empty());
        let body = match (raised.kind, raised.body.clone(), thread) {
            (Kind::Errors, Some(error), Some(title)) => t_with(
                "drift.notification.threadError",
                &[("title", &title), ("error", &error)],
            ),
            (Kind::Permissions, Some(what), title) => {
                let title = title.unwrap_or_else(|| t("drift.thread.untitled").into());
                format!("{what} · {title}")
            }
            (_, Some(body), _) => body,
            (_, None, Some(title)) => title,
            (_, None, None) => t("drift.notification.threadFinished").into(),
        };
        self.alert(&raised, body, cx);
    }

    /// Tells the user a prompt could not be sent.
    pub fn alert_unsent(&mut self, session: &str, error: String, cx: &mut Context<Self>) {
        let raised = Raised {
            kind: Kind::Errors,
            session: session.to_string(),
            title: "notification.session.error.title",
            body: None,
        };
        self.alert(&raised, error, cx);
    }

    fn alert(&mut self, raised: &Raised, body: String, cx: &mut Context<Self>) {
        let Alert { notify, sound } = self.prefs.alerts.of(raised.kind).clone();
        if let Some(sound) = sound {
            self.play_sound(&sound, cx);
        }
        if notify && cx.active_window().is_none() {
            cx.show_system_notification(SystemNotification {
                tag: raised.session.clone().into(),
                title: t(raised.title).into(),
                body: body.into(),
                actions: Vec::new(),
            });
        }
    }

    pub fn play_sound(&mut self, id: &str, cx: &mut Context<Self>) {
        let own = (id == sound::CUSTOM).then(|| self.prefs.own_sound()).flatten();
        let id = id.to_string();
        self.alerts.playing = Some(cx.background_executor().spawn(async move {
            let sound = match own {
                Some(path) => crate::host::files::kept(&path).ok().zip(sound::mime(&path)),
                None => sound::shipped(&id).zip(Some("audio/aac")),
            };
            let Some((bytes, mime)) = sound else {
                return;
            };
            if let Err(error) = crate::host::sound::play(bytes, mime).await {
                eprintln!("drift: sound not played: {error}");
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn reply(status: &str, error: Option<&str>) -> Event {
        let message = json!({
            "id": "m", "sessionId": "s", "role": "assistant", "status": status, "error": error, "cost": 0.0,
            "createdAt": 0, "usage": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
        });
        Event::MessageUpdated {
            message: serde_json::from_value(message).expect("a message"),
        }
    }

    fn idle() -> Event {
        Event::SessionStatusChanged {
            session_id: "s".into(),
            status: SessionStatus::Idle,
        }
    }

    fn after(events: &[Event]) -> Option<(Kind, Option<String>)> {
        let mut alerts = Alerts::default();
        for event in events {
            assert_eq!(alerts.raise(event, true), None);
        }
        alerts.raise(&idle(), true).map(|raised| (raised.kind, raised.body))
    }

    #[test]
    fn a_turn_says_how_it_ended() {
        assert_eq!(after(&[reply("done", None)]), Some((Kind::Agent, None)));
        assert_eq!(
            after(&[reply("error", Some("overloaded"))]),
            Some((Kind::Errors, Some("overloaded".into())))
        );
        assert_eq!(after(&[reply("aborted", None)]), None);
    }

    #[test]
    fn a_retry_that_went_well_is_no_error() {
        assert_eq!(
            after(&[reply("error", Some("overloaded")), reply("done", None)]),
            Some((Kind::Agent, None))
        );
    }

    #[test]
    fn a_conversation_that_was_not_running_ends_nothing() {
        assert_eq!(Alerts::default().raise(&idle(), false), None);
    }
}
