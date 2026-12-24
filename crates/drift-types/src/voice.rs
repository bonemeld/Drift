//! Dictation and speech.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A provider as Settings > Voice lists it.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProvider {
    pub id: String,
    pub name: String,
    pub transcription: bool,
    pub speech: bool,
    /// The saved key's last four characters; never the key.
    pub key: Option<String>,
}

/// One dictated phrase for a provider, `local` being this computer.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Transcription {
    pub provider: String,
    /// The speech model this computer uses.
    #[serde(default)]
    pub model: Option<String>,
    /// 16 kHz mono 16-bit little-endian samples, base64.
    pub audio: String,
    /// An ISO 639-1 code; left out or `auto`, the provider detects the language.
    #[serde(default)]
    pub language: Option<String>,
    /// Words the provider should expect: repo names, libraries, flags.
    #[serde(default)]
    pub keyterms: Vec<String>,
}

/// One piece of a reply to speak.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Speech {
    pub provider: String,
    pub text: String,
    /// The provider's voice; its default when left out.
    #[serde(default)]
    pub voice: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpokenAudio {
    /// The audio file, base64.
    pub audio: String,
    pub mime: String,
}

/// Whether this computer can transcribe, how fast, and with which models.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalVoice {
    /// The recognizer ships with this build.
    pub supported: bool,
    /// It runs on the graphics card.
    pub accelerated: bool,
    pub models: Vec<LocalModel>,
    pub download: Option<ModelDownload>,
    /// Why the last download ended without its model.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct LocalModel {
    pub id: String,
    pub bytes: u64,
    pub installed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ModelDownload {
    pub model: String,
    pub received: u64,
    pub total: u64,
}

/// Where a voice comes from, as ElevenLabs sorts its voices.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum VoiceGroup {
    /// The provider's own premade voices.
    Default,
    /// Voices the account cloned, designed or trained.
    Custom,
    /// Voices from the public library the account saved.
    Community,
    /// Voices shared with the account's workspace.
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SpeechVoice {
    pub id: String,
    pub name: String,
    pub group: VoiceGroup,
    /// What its labels say of it: gender, age, accent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The provider that is this computer.
pub const LOCAL: &str = "local";
