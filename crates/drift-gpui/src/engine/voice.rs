//! Dictation and speech: keys, the requests they make, and this computer's own speech models.

use drift_engine::api::voice::{Transcript, VoiceKey, VoiceState};
use drift_engine::voice::{LocalVoice, Speech, SpeechVoice, SpokenAudio, Transcription, VoiceProvider};

use super::{Client, Error, Method, encoded};

impl Client {
    pub async fn voice_providers(&self) -> Result<Vec<VoiceProvider>, Error> {
        let state: VoiceState = self.get("/voice".into()).await?;
        Ok(state.providers)
    }

    pub async fn set_voice_key(&self, provider: &str, key: &str) -> Result<Vec<VoiceProvider>, Error> {
        let key = VoiceKey {
            provider: provider.into(),
            key: key.into(),
        };
        let state: VoiceState = self.put("/voice/keys".into(), &key).await?;
        Ok(state.providers)
    }

    pub async fn remove_voice_key(&self, provider: &str) -> Result<Vec<VoiceProvider>, Error> {
        let path = format!("/voice/keys?provider={}", encoded(provider));
        let state: VoiceState = self.send(Method::DELETE, path, None).await?;
        Ok(state.providers)
    }

    /// The words of one phrase.
    pub async fn transcribe(&self, phrase: &Transcription) -> Result<String, Error> {
        let heard: Transcript = self.post("/voice/transcribe".into(), phrase).await?;
        Ok(heard.text)
    }

    pub async fn speak(&self, speech: &Speech) -> Result<SpokenAudio, Error> {
        self.post("/voice/speak".into(), speech).await
    }

    /// The voices of the account behind a provider's key.
    pub async fn speech_voices(&self, provider: &str) -> Result<Vec<SpeechVoice>, Error> {
        self.get(format!("/voice/voices?provider={}", encoded(provider))).await
    }

    /// Whether this computer can transcribe, with which models, and the one downloading.
    pub async fn local_voice(&self) -> Result<LocalVoice, Error> {
        self.get("/voice/local".into()).await
    }

    pub async fn download_voice_model(&self, id: &str) -> Result<LocalVoice, Error> {
        self.post(format!("/voice/local/{}", encoded(id)), &()).await
    }

    /// Stops a model's download, or deletes the model.
    pub async fn remove_voice_model(&self, id: &str) -> Result<LocalVoice, Error> {
        self.send(Method::DELETE, format!("/voice/local/{}", encoded(id)), None)
            .await
    }
}
