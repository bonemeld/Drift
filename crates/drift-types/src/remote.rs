//! The computers a device drives, as `drift-remote-client` keeps them and its screens list them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::alert::Kind;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    /// Its address on the network it was last reached on.
    pub address: Option<String>,
    /// It can be reached away from its network, through its tunnel.
    pub anywhere: bool,
    /// The one driven now, or last.
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub computers: Vec<Computer>,
    /// This device's own Drift, by its name, where it has one.
    pub local: Option<String>,
    /// Each computer shows as a tab at the top of a desktop's sidebar.
    pub tabs: bool,
}

/// A computer that answered nearby.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nearby {
    pub id: String,
    pub name: String,
    pub address: String,
    pub linked: bool,
}

/// A computer asked to accept this device, while its user decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub id: String,
    pub name: String,
    /// The code both screens show.
    pub code: String,
}

/// What the phone app does of its own accord, as its settings show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// It tells its user what needs them while it is out of sight.
    pub watches: bool,
    /// It asks who is there after a while away; none when the phone has no fingerprint, face or PIN to ask for.
    pub locks: Option<bool>,
}

/// How the phone app watches the computer while it is out of sight.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    pub on: bool,
    pub kinds: Vec<Kind>,
    /// The strings its notifications are made of, by key, as only the window has the translations.
    pub words: BTreeMap<String, String>,
}

/// Something the phone gave the app for the window to act on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    /// The conversation of a notification that was tapped.
    pub session: Option<String>,
    /// What another app shared.
    pub text: Option<String>,
    pub files: Vec<HandedFile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandedFile {
    pub name: String,
    /// Its bytes, base64.
    pub data: String,
}

/// How the window looks, for the phone's own bars around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// `#rrggbb`.
    pub background: String,
    pub light: bool,
}
