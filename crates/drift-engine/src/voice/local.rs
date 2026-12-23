//! Transcription on this computer with whisper.cpp, which ships beside the app as a program of its own. A model is
//! fetched only when asked for, and recorded audio never leaves the machine.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

use super::{Phrase, VoiceError};
use crate::Engine;

/// The provider that is this computer.
pub const LOCAL: &str = "local";
const NAME: &str = "Whisper";
const HOST: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";
/// A slow processor finishes a phrase well inside this.
const TIMEOUT: Duration = Duration::from_secs(180);

struct Model {
    id: &'static str,
    file: &'static str,
    sha1: &'static str,
    bytes: u64,
}

/// Sizes and hashes as whisper.cpp's model repository publishes them, best first.
const MODELS: [Model; 3] = [
    Model {
        id: "large-v3-turbo-q5_0",
        file: "ggml-large-v3-turbo-q5_0.bin",
        sha1: "e050f7970618a659205450ad97eb95a18d69c9ee",
        bytes: 574_041_195,
    },
    Model {
        id: "small-q5_1",
        file: "ggml-small-q5_1.bin",
        sha1: "6fe57ddcfdd1c6b07cdcc73aaf620810ce5fc771",
        bytes: 190_085_487,
    },
    Model {
        id: "base-q5_1",
        file: "ggml-base-q5_1.bin",
        sha1: "a3733eda680ef76256db5fc5dd9de8629e62c5e7",
        bytes: 59_707_625,
    },
];

fn model(id: &str) -> Result<&'static Model, VoiceError> {
    MODELS
        .iter()
        .find(|model| model.id == id)
        .ok_or_else(|| VoiceError::Invalid(format!("unknown speech model: {id}")))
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

/// One download at a time, and how the last one failed.
#[derive(Default)]
pub(crate) struct Downloads(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    running: Option<(ModelDownload, CancellationToken)>,
    failed: Option<String>,
}

/// The recognizer, the graphics card's first when it can run.
struct Recognizers {
    accelerated: Option<PathBuf>,
    plain: Option<PathBuf>,
}

impl Recognizers {
    fn find() -> Self {
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.to_path_buf()));
        let named = |name: &str| {
            let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
            beside.as_ref().map(|dir| dir.join(file)).filter(|path| path.is_file())
        };

        Self {
            accelerated: named("whisper-cli-vulkan").filter(|_| vulkan_ready()),
            plain: named("whisper-cli"),
        }
    }
}

/// The accelerated recognizer imports `vulkan-1.dll` as it loads, so it cannot start without a driver.
fn vulkan_ready() -> bool {
    std::env::var_os("SystemRoot").is_some_and(|root| Path::new(&root).join("System32").join("vulkan-1.dll").is_file())
}

impl Engine {
    fn voice_models(&self) -> PathBuf {
        self.data_dir.join("voice-models")
    }

    pub fn local_voice(&self) -> LocalVoice {
        let recognizers = Recognizers::find();
        let folder = self.voice_models();
        let slot = self.voice_downloads.0.lock().unwrap();

        LocalVoice {
            supported: recognizers.accelerated.is_some() || recognizers.plain.is_some(),
            accelerated: recognizers.accelerated.is_some(),
            models: MODELS
                .iter()
                .map(|model| LocalModel {
                    id: model.id.into(),
                    bytes: model.bytes,
                    installed: folder.join(model.file).is_file(),
                })
                .collect(),
            download: slot.running.as_ref().map(|(download, _)| download.clone()),
            failed: slot.failed.clone(),
        }
    }

    /// Starts fetching a model; [`Engine::local_voice`] says how far it is.
    pub fn download_voice_model(self: &Arc<Self>, id: &str) -> Result<(), VoiceError> {
        let model = model(id)?;
        if self.voice_models().join(model.file).is_file() {
            return Ok(());
        }
        let cancelled = CancellationToken::new();
        {
            let mut slot = self.voice_downloads.0.lock().unwrap();
            if slot.running.is_some() {
                return Err(VoiceError::Invalid("a speech model is already downloading".into()));
            }
            let download = ModelDownload {
                model: model.id.into(),
                received: 0,
                total: model.bytes,
            };
            *slot = Slot {
                running: Some((download, cancelled.clone())),
                failed: None,
            };
        }

        let engine = self.clone();
        tokio::spawn(async move {
            let fetched = tokio::select! {
                () = cancelled.cancelled() => Ok(()),
                fetched = engine.fetch_voice_model(model, HOST) => fetched,
            };
            let _ = std::fs::remove_file(engine.partial(model));
            *engine.voice_downloads.0.lock().unwrap() = Slot {
                running: None,
                failed: fetched.err().map(|error| error.to_string()),
            };
        });

        Ok(())
    }

    fn partial(&self, model: &Model) -> PathBuf {
        self.voice_models().join(model.file).with_extension("part")
    }

    /// The file takes its own name only once whole and as published, so a broken download never looks installed.
    async fn fetch_voice_model(&self, model: &Model, host: &str) -> Result<(), VoiceError> {
        let failed = |error: &dyn std::fmt::Display| VoiceError::Failed(NAME, error.to_string());
        std::fs::create_dir_all(self.voice_models()).map_err(|error| failed(&error))?;
        let mut answer = self
            .http
            .get(format!("{host}/{}", model.file))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| failed(&error))?;
        let total = answer.content_length().unwrap_or(model.bytes);

        let partial = self.partial(model);
        let mut file = std::fs::File::create(&partial).map_err(|error| failed(&error))?;
        let mut hasher = Sha1::new();
        let mut received = 0;
        while let Some(chunk) = answer.chunk().await.map_err(|error| failed(&error))? {
            hasher.update(&chunk);
            file.write_all(&chunk).map_err(|error| failed(&error))?;
            received += chunk.len() as u64;
            if let Some((download, _)) = &mut self.voice_downloads.0.lock().unwrap().running {
                (download.received, download.total) = (received, total);
            }
        }
        drop(file);

        if crate::hex_bytes(&hasher.finalize()) != model.sha1 {
            return Err(failed(&"the download is not the file published"));
        }
        std::fs::rename(&partial, self.voice_models().join(model.file)).map_err(|error| failed(&error))
    }

    /// Stops a model's download, or deletes its file.
    pub fn remove_voice_model(&self, id: &str) -> Result<(), VoiceError> {
        let model = model(id)?;
        if let Some((download, cancel)) = &self.voice_downloads.0.lock().unwrap().running
            && download.model == model.id
        {
            cancel.cancel();
            return Ok(());
        }

        match std::fs::remove_file(self.voice_models().join(model.file)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(VoiceError::Failed(NAME, error.to_string()))
            }
            _ => Ok(()),
        }
    }

    pub(super) async fn transcribe_locally(&self, id: &str, phrase: &Phrase) -> Result<String, VoiceError> {
        let model = self.voice_models().join(model(id)?.file);
        if !model.is_file() {
            return Err(VoiceError::Invalid("the speech model is not downloaded".into()));
        }
        let Recognizers { accelerated, plain } = Recognizers::find();
        let Some(accelerated) = accelerated else {
            let plain = plain.ok_or_else(|| VoiceError::Invalid("this build has no speech recognizer".into()))?;
            return recognize(&plain, &model, phrase).await;
        };
        // A driver that says it has Vulkan but cannot run it leaves the processor.
        match (recognize(&accelerated, &model, phrase).await, plain) {
            (Err(_), Some(plain)) => recognize(&plain, &model, phrase).await,
            (heard, _) => heard,
        }
    }
}

/// The recognizer reads a file, which goes as soon as it is done.
struct Recording(PathBuf);

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn recognize(program: &Path, model: &Path, phrase: &Phrase) -> Result<String, VoiceError> {
    let failed = |error: std::io::Error| VoiceError::Failed(NAME, error.to_string());
    let name = format!("{}.wav", crate::random_hex(8));
    let recording = Recording(crate::platform::temp::folder("voice").join(name));
    std::fs::write(&recording.0, &phrase.wav).map_err(failed)?;

    let mut command = tokio::process::Command::new(program);
    command
        .arg("-m")
        .arg(model)
        .arg("-f")
        .arg(&recording.0)
        .args(["-l", phrase.language.as_deref().unwrap_or("auto")])
        .args(["-nt", "-np", "-sns"])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if let Some(prompt) = phrase.prompt() {
        command.args(["--prompt", &prompt]);
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(TIMEOUT, command.output())
        .await
        .map_err(|_| VoiceError::Failed(NAME, "timed out".into()))?
        .map_err(failed)?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(VoiceError::Failed(NAME, why));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use axum::routing::get;

    use super::*;

    fn engine() -> Arc<Engine> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let folder = crate::platform::temp::test_run().join(format!("drift-voice-{}", crate::random_hex(4)));
        let options = crate::Options {
            file_credentials: true,
            ..Default::default()
        };
        Engine::open_with(&folder, options).unwrap()
    }

    /// A host with one small model, and that model as published.
    async fn host() -> (String, Model) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let router = axum::Router::new().route("/tiny.bin", get(|| async { "abc" }));
        tokio::spawn(async move { axum::serve(listener, router).await });
        let tiny = Model {
            id: "tiny",
            file: "tiny.bin",
            sha1: "a9993e364706816aba3e25717850c26c9cd0d89d",
            bytes: 3,
        };
        (host, tiny)
    }

    #[tokio::test]
    async fn a_model_is_kept_only_when_it_is_the_one_published() {
        let engine = engine();
        let (host, mut tiny) = host().await;
        engine.fetch_voice_model(&tiny, &host).await.unwrap();
        let kept = engine.voice_models().join("tiny.bin");
        assert_eq!(std::fs::read(&kept).unwrap(), b"abc");

        std::fs::remove_file(&kept).unwrap();
        tiny.sha1 = "0000000000000000000000000000000000000000";
        assert!(engine.fetch_voice_model(&tiny, &host).await.is_err());
        tiny.file = "missing.bin";
        assert!(engine.fetch_voice_model(&tiny, &host).await.is_err());
        assert!(!kept.exists());
    }

    #[tokio::test]
    async fn models_are_known_by_id_and_listed_as_they_are_on_disk() {
        let engine = engine();
        assert!(engine.download_voice_model("../../etc/passwd").is_err());
        assert!(engine.remove_voice_model("").is_err());
        assert!(engine.local_voice().models.iter().all(|model| !model.installed));

        std::fs::create_dir_all(engine.voice_models()).unwrap();
        std::fs::write(engine.voice_models().join("ggml-base-q5_1.bin"), "x").unwrap();
        let installed = |engine: &Engine| {
            let models = engine.local_voice().models;
            models
                .into_iter()
                .filter(|model| model.installed)
                .map(|model| model.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(installed(&engine), ["base-q5_1"]);
        engine.remove_voice_model("base-q5_1").unwrap();
        engine.remove_voice_model("base-q5_1").unwrap();
        assert!(installed(&engine).is_empty());
    }
}
