//! What only Android can do, in `DriftPlugin.kt`: name this phone, show notifications, stay awake out of sight, ask
//! who is there, keep a secret and colour its own bars. What Android has to say comes back as [`Said`].

use std::sync::Arc;

use drift_remote_client::Notice;
use drift_types::remote::{Handed, Look};
use serde::Deserialize;
use tauri::Manager;

/// What the phone tells the app.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Said {
    Hidden,
    Shown,
    /// Something the app was opened with.
    Handed(Handed),
    /// A permission was answered on its notification.
    Answered {
        tag: String,
        allow: bool,
    },
}

/// The Kotlin plugin on Android; elsewhere (the tests' host) the phone can do nothing.
pub(crate) struct Native {
    #[cfg(target_os = "android")]
    handle: tauri::plugin::PluginHandle<tauri::Wry>,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
struct Text {
    text: Option<String>,
}

#[cfg(target_os = "android")]
impl Native {
    fn call<T: serde::de::DeserializeOwned>(&self, command: &str, args: impl serde::Serialize) -> Option<T> {
        self.handle
            .run_mobile_plugin(command, args)
            .inspect_err(|error| eprintln!("drift: {command}: {error}"))
            .ok()
    }

    /// The name the user gave this phone in its settings, else its model; how the PC lists it.
    pub(crate) fn device_name(&self) -> String {
        #[derive(Deserialize)]
        struct Named {
            name: String,
        }

        self.call::<Named>("deviceName", ())
            .map_or_else(|| "Android".into(), |named| named.name)
    }

    /// Hears what the phone says from now on, and what it said until now.
    pub(crate) fn listen(&self, heard: impl Fn(Said) + Send + Sync + 'static) {
        #[derive(serde::Serialize)]
        struct Args {
            events: tauri::ipc::Channel,
        }

        let events = tauri::ipc::Channel::new(move |body| {
            let said = match body {
                tauri::ipc::InvokeResponseBody::Json(json) => serde_json::from_str(&json),
                tauri::ipc::InvokeResponseBody::Raw(bytes) => serde_json::from_slice(&bytes),
            };
            match said {
                Ok(said) => heard(said),
                Err(error) => eprintln!("drift: the phone said something unknown: {error}"),
            }
            Ok(())
        });
        self.call::<()>("listen", Args { events });
    }

    pub(crate) fn notify(&self, notice: &Notice) {
        self.call::<()>("notice", notice);
    }

    pub(crate) fn withdraw(&self, tag: &str) {
        self.call::<()>("withdraw", serde_json::json!({ "tag": tag }));
    }

    pub(crate) fn stay(&self, label: Option<&str>) -> bool {
        self.switched("stay", serde_json::json!({ "label": label }))
            .unwrap_or_default()
    }

    pub(crate) fn locks(&self) -> Option<bool> {
        self.switched("locks", serde_json::json!({}))
    }

    fn switched(&self, command: &str, args: serde_json::Value) -> Option<bool> {
        #[derive(Deserialize)]
        struct Switched {
            on: Option<bool>,
        }

        self.call::<Switched>(command, args)?.on
    }

    pub(crate) fn set_lock(&self, on: bool) {
        self.call::<()>("setLock", serde_json::json!({ "on": on }));
    }

    pub(crate) fn dress(&self, look: &Look) {
        self.call::<()>("dress", look);
    }

    pub(crate) fn seal(&self, secret: &str) -> Option<String> {
        self.kept("seal", secret)
    }

    pub(crate) fn open(&self, sealed: &str) -> Option<String> {
        self.kept("open", sealed)
    }

    fn kept(&self, command: &str, text: &str) -> Option<String> {
        self.call::<Text>(command, serde_json::json!({ "text": text }))?.text
    }

    pub(crate) fn clipboard(&self) -> Option<String> {
        self.call::<Text>("clipboard", ())?.text
    }
}

#[cfg(not(target_os = "android"))]
#[expect(clippy::unused_self, reason = "on Android each asks the phone")]
impl Native {
    pub(crate) fn device_name(&self) -> String {
        "Android".into()
    }

    pub(crate) fn listen(&self, _: impl Fn(Said) + Send + Sync + 'static) {}

    pub(crate) fn notify(&self, _: &Notice) {}

    pub(crate) fn withdraw(&self, _: &str) {}

    pub(crate) fn stay(&self, _: Option<&str>) -> bool {
        false
    }

    pub(crate) fn locks(&self) -> Option<bool> {
        None
    }

    pub(crate) fn set_lock(&self, _: bool) {}

    pub(crate) fn dress(&self, _: &Look) {}

    pub(crate) fn clipboard(&self) -> Option<String> {
        None
    }

    pub(crate) fn seal(&self, _: &str) -> Option<String> {
        None
    }

    pub(crate) fn open(&self, _: &str) -> Option<String> {
        None
    }
}

/// Registers the Kotlin plugin and keeps its handle as an `Arc<Native>`.
pub(crate) fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("drift")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            let native = Native {
                handle: api.register_android_plugin("dev.drift.remote", "DriftPlugin")?,
            };
            #[cfg(not(target_os = "android"))]
            let native = {
                let _ = api;
                Native {}
            };

            app.manage(Arc::new(native));
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_phone_says_is_understood() {
        let said = |json: &str| serde_json::from_str::<Said>(json).unwrap();
        assert!(matches!(said(r#"{"kind":"hidden"}"#), Said::Hidden));
        assert!(
            matches!(said(r#"{"tag":"p","allow":true,"kind":"answered"}"#), Said::Answered { tag, allow: true } if tag == "p")
        );
        let Said::Handed(handed) = said(r#"{"text":"look","files":[{"name":"a.txt","data":"aGk="}],"kind":"handed"}"#)
        else {
            panic!("something was handed over");
        };
        assert_eq!(
            (handed.text.as_deref(), handed.files[0].name.as_str()),
            (Some("look"), "a.txt")
        );
    }
}
