//! What of an engine's events its user should hear about, and in which words: the window's own alerts, and the phone
//! app's while it is out of sight.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::event::{Event, SessionStatus};
use crate::session::{Message, MessageStatus, Role};

/// What an alert is about; each has its own switch and sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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

pub const ANSWERED: &str = "notification.session.responseReady.title";
pub const FAILED: &str = "notification.session.error.title";
pub const PERMISSION: &str = "notification.permission.title";
pub const QUESTION: &str = "notification.question.title";
const THREAD_ERROR: &str = "drift.notification.threadError";
const FINISHED: &str = "drift.notification.threadFinished";
const UNTITLED: &str = "drift.thread.untitled";
/// Every string an alert may be made of, for one made where the translations are not.
pub const WORDS: [&str; 7] = [ANSWERED, FAILED, PERMISSION, QUESTION, THREAD_ERROR, FINISHED, UNTITLED];

/// Something to tell the user about a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raised {
    pub kind: Kind,
    pub session: String,
    /// The key of its title.
    pub title: &'static str,
    /// What to say under the title; the conversation's own title when `None`.
    pub body: Option<String>,
    /// The conversation's turn ended; a subagent's end is its parent's to act on.
    pub ended: bool,
    /// The permission or question waited for.
    pub request: Option<String>,
}

impl Raised {
    /// What it says of a conversation titled `thread`, in the words `say` has for each key.
    pub fn says(&self, thread: Option<&str>, say: impl Fn(&str) -> String) -> String {
        let thread = thread.filter(|title| !title.is_empty());
        match (self.kind, self.body.as_deref(), thread) {
            (Kind::Errors, Some(error), Some(title)) => say(THREAD_ERROR)
                .replace("{{title}}", title)
                .replace("{{error}}", error),
            (Kind::Permissions, Some(what), title) => {
                let title = title.map_or_else(|| say(UNTITLED), str::to_string);
                format!("{what} \u{b7} {title}")
            }
            (_, Some(body), _) => body.to_string(),
            (_, None, Some(title)) => title.to_string(),
            (_, None, None) => say(FINISHED),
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

/// Follows events for what is worth an alert.
#[derive(Default)]
pub struct Alerts {
    endings: HashMap<String, Ending>,
}

impl Alerts {
    /// Whether `event` is one this has to see; the rest need not reach whoever only waits for alerts.
    pub fn follows(event: &Event) -> bool {
        matches!(
            event,
            Event::MessageUpdated { .. }
                | Event::SessionDeleted { .. }
                | Event::SessionStatusChanged { .. }
                | Event::PermissionAsked { .. }
                | Event::PermissionReplied { .. }
                | Event::QuestionAsked { .. }
                | Event::QuestionReplied { .. }
        )
    }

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
    pub fn raise(&mut self, event: &Event, running: bool) -> Option<Raised> {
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
                    Some(Ending::Failed(why)) => (Kind::Errors, FAILED, Some(why)),
                    None => (Kind::Agent, ANSWERED, None),
                };
                Some(Raised {
                    kind,
                    session: session_id.clone(),
                    title,
                    body,
                    ended: true,
                    request: None,
                })
            }
            Event::PermissionAsked { request } => Some(Raised {
                kind: Kind::Permissions,
                session: request.session_id.clone(),
                title: PERMISSION,
                body: Some(request.ask.title.clone()),
                ended: false,
                request: Some(request.id.clone()),
            }),
            Event::QuestionAsked { request } => Some(Raised {
                kind: Kind::Agent,
                session: request.session_id.clone(),
                title: QUESTION,
                body: request.questions.first().map(|question| question.header.clone()),
                ended: false,
                request: Some(request.id.clone()),
            }),
            _ => None,
        }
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
            assert!(Alerts::follows(event));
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

    #[test]
    fn an_alert_names_its_conversation() {
        let mut raised = Alerts::default().raise(&idle(), true).unwrap();
        let say = |key: &str| match key {
            THREAD_ERROR => "{{title}} - {{error}}".into(),
            other => other.to_string(),
        };
        assert_eq!(raised.says(Some("Fix it"), say), "Fix it");
        assert_eq!(raised.says(Some(""), say), FINISHED);
        raised.body = Some("overloaded".into());
        raised.kind = Kind::Errors;
        assert_eq!(raised.says(Some("Fix it"), say), "Fix it - overloaded");
        raised.kind = Kind::Permissions;
        assert_eq!(raised.says(None, say), format!("overloaded \u{b7} {UNTITLED}"));
    }
}
