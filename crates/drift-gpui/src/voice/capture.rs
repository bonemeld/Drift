//! What a microphone gives, whichever host has it.

/// Why a microphone gives nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The system, or its user, keeps Drift from the microphone.
    Denied,
    Missing,
    Failed,
}

pub enum Heard {
    Started,
    Block(Vec<i16>),
    Lost(Trouble),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}
