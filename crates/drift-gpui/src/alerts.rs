//! Alerts: a sound, and a system notification while the window is not in front, when a conversation finishes,
//! fails, or waits on the user.

pub use drift_types::alert::Kind;
use drift_types::alert::{self, Raised};
use drift_types::event::Event;
use drift_types::permission::Reply;
use gpui_kit::{Context, SystemNotification, SystemNotificationAction, Task, Window};

use crate::app::Shell;
use crate::i18n::{find, t};
use crate::prefs::Alert;
use crate::sound;

#[derive(Default)]
pub struct Alerts {
    follows: alert::Alerts,
    /// The sound playing now; the next one cuts it off.
    playing: Option<Task<()>>,
}

impl Shell {
    /// Opens a notification's conversation when it is clicked, in front of whatever covered the window.
    pub fn answer_notifications(window: &Window, cx: &mut Context<Self>) {
        let (window, shell) = (window.window_handle(), cx.weak_entity());
        cx.on_system_notification_response(move |response, cx| {
            if let Some((answer, request)) = response.action_id.as_deref().and_then(|id| id.split_once(' ')) {
                let allow = answer == "allow";
                shell
                    .update(cx, |shell, cx| shell.answer_from_notification(request, allow, cx))
                    .ok();
                return;
            }
            window
                .update(cx, |_, window, cx| {
                    window.activate_window();
                    shell
                        .update(cx, |shell, cx| {
                            shell.uncover(cx);
                            shell.open(Some(response.tag.to_string()), window, cx);
                        })
                        .ok();
                })
                .ok();
        });
    }

    /// Allows or denies a permission from its notification's own buttons.
    fn answer_from_notification(&mut self, request: &str, allow: bool, cx: &mut Context<Self>) {
        let reply = if allow { Reply::Once } else { Reply::Deny };
        self.reply_permission(request.to_string(), reply, cx);
    }

    /// Alerts the user to what `event` says; called before the event changes anything.
    pub fn alert_to(&mut self, event: &Event, cx: &mut Context<Self>) {
        let running =
            matches!(event, Event::SessionStatusChanged { session_id, .. } if self.running.contains(session_id));
        let Some(raised) = self.alerts.follows.raise(event, running) else {
            return;
        };
        let session = self.session(&raised.session);
        if raised.ended && session.is_some_and(|session| session.parent_id.is_some()) {
            return;
        }
        let thread = session.map(|session| session.title.as_str());
        let body = raised.says(thread, |key| find(key).unwrap_or_default().to_string());
        self.alert(&raised, body, cx);
    }

    /// Tells the user a prompt could not be sent.
    pub fn alert_unsent(&mut self, session: &str, error: String, cx: &mut Context<Self>) {
        let raised = Raised {
            kind: Kind::Errors,
            session: session.to_string(),
            title: alert::FAILED,
            body: None,
            ended: false,
            request: None,
        };
        self.alert(&raised, error, cx);
    }

    fn alert(&mut self, raised: &Raised, body: String, cx: &mut Context<Self>) {
        let Alert { notify, sound } = self.prefs.alerts.of(raised.kind).clone();
        if let Some(sound) = sound {
            self.play_sound(&sound, cx);
        }
        if notify && cx.active_window().is_none() {
            let answers = [
                ("allow", "drift.permissions.decision.allow"),
                ("deny", "drift.permissions.decision.deny"),
            ];
            let request = raised.request.as_ref().filter(|_| raised.kind == Kind::Permissions);
            let actions = request.into_iter().flat_map(|request| {
                answers.map(|(answer, label)| SystemNotificationAction {
                    id: format!("{answer} {request}").into(),
                    label: t(label).into(),
                })
            });
            let notification = SystemNotification {
                tag: raised.session.clone().into(),
                title: find(raised.title).unwrap_or_default().into(),
                body: body.into(),
                actions: actions.collect(),
            };
            crate::host::notify(notification, cx);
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
