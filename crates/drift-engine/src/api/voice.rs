use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::error::ApiError;
use crate::Engine;
use crate::voice::{LocalVoice, Speech, SpeechVoice, SpokenAudio, Transcription, VoiceError, VoiceProvider};

/// Settings > Voice: the cloud providers and which have a key, shown by its last characters.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VoiceState {
    pub providers: Vec<VoiceProvider>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Transcript {
    pub text: String,
}

impl From<VoiceError> for ApiError {
    fn from(error: VoiceError) -> Self {
        let status = if error.is_request() {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::BAD_GATEWAY
        };
        Self::new(status, "voice", error.to_string())
    }
}

fn state(engine: &Engine) -> Json<VoiceState> {
    Json(VoiceState {
        providers: engine.voice_providers(),
    })
}

#[utoipa::path(get, path = "/voice", operation_id = "getVoice", responses((status = 200, body = VoiceState)))]
pub(super) async fn get(State(engine): State<Arc<Engine>>) -> Json<VoiceState> {
    state(&engine)
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct VoiceKey {
    pub provider: String,
    pub key: String,
}

/// Saves a provider's key in the credential store, replacing the one it had.
#[utoipa::path(put, path = "/voice/keys", operation_id = "setVoiceKey", request_body = VoiceKey, responses((status = 200, body = VoiceState)))]
pub(super) async fn set_key(
    State(engine): State<Arc<Engine>>,
    Json(body): Json<VoiceKey>,
) -> Result<Json<VoiceState>, ApiError> {
    engine.set_voice_key(&body.provider, &body.key)?;

    Ok(state(&engine))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct ProviderParam {
    pub provider: String,
}

#[utoipa::path(delete, path = "/voice/keys", operation_id = "removeVoiceKey", params(ProviderParam), responses((status = 200, body = VoiceState)))]
pub(super) async fn remove_key(
    State(engine): State<Arc<Engine>>,
    Query(query): Query<ProviderParam>,
) -> Result<Json<VoiceState>, ApiError> {
    engine.remove_voice_key(&query.provider)?;

    Ok(state(&engine))
}

/// Transcribes one dictated phrase with the provider named, `local` being this computer; a failure names why and tries no other.
#[utoipa::path(post, path = "/voice/transcribe", operation_id = "transcribeSpeech", request_body = Transcription, responses((status = 200, body = Transcript)))]
pub(super) async fn transcribe(
    State(engine): State<Arc<Engine>>,
    Json(body): Json<Transcription>,
) -> Result<Json<Transcript>, ApiError> {
    let text = engine.voice_transcribe(&body).await?;

    Ok(Json(Transcript { text }))
}

/// Speaks one piece of a reply with the cloud provider named.
#[utoipa::path(post, path = "/voice/speak", operation_id = "speakText", request_body = Speech, responses((status = 200, body = SpokenAudio)))]
pub(super) async fn speak(
    State(engine): State<Arc<Engine>>,
    Json(body): Json<Speech>,
) -> Result<Json<SpokenAudio>, ApiError> {
    Ok(Json(engine.voice_speak(&body).await?))
}

/// The voices a speech provider offers the account behind its saved key: its own, saved and premade ones.
#[utoipa::path(get, path = "/voice/voices", operation_id = "speechVoices", params(ProviderParam), responses((status = 200, body = Vec<SpeechVoice>)))]
pub(super) async fn voices(
    State(engine): State<Arc<Engine>>,
    Query(query): Query<ProviderParam>,
) -> Result<Json<Vec<SpeechVoice>>, ApiError> {
    Ok(Json(engine.speech_voices(&query.provider).await?))
}

/// Transcription on this computer: whether it can, its models, and the one being downloaded.
#[utoipa::path(get, path = "/voice/local", operation_id = "localVoice", responses((status = 200, body = LocalVoice)))]
pub(super) async fn local(State(engine): State<Arc<Engine>>) -> Json<LocalVoice> {
    Json(engine.local_voice())
}

/// Starts downloading a speech model.
#[utoipa::path(post, path = "/voice/local/{model}", operation_id = "downloadVoiceModel", params(("model" = String, Path)), responses((status = 200, body = LocalVoice)))]
pub(super) async fn download_model(
    State(engine): State<Arc<Engine>>,
    Path(model): Path<String>,
) -> Result<Json<LocalVoice>, ApiError> {
    engine.download_voice_model(&model)?;

    Ok(Json(engine.local_voice()))
}

/// Stops a speech model's download, or deletes the model.
#[utoipa::path(delete, path = "/voice/local/{model}", operation_id = "removeVoiceModel", params(("model" = String, Path)), responses((status = 200, body = LocalVoice)))]
pub(super) async fn remove_model(
    State(engine): State<Arc<Engine>>,
    Path(model): Path<String>,
) -> Result<Json<LocalVoice>, ApiError> {
    engine.remove_voice_model(&model)?;

    Ok(Json(engine.local_voice()))
}
