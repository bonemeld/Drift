//! The computers a device drives, as `drift-remote-client` keeps them and its screens list them.

use serde::{Deserialize, Serialize};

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
