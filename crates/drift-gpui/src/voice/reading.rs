//! Replies read aloud, by this computer's own voices or a provider's.

use base64::Engine as _;
use drift_types::voice::{LOCAL, Speech};
use gpui_kit::{AsyncApp, Context, Task};

use super::speakable;
use crate::app::Shell;
use crate::engine::Client;
use crate::host::sound;
use crate::i18n::t;

/// Below the providers' limit, and short enough that the first piece is heard soon.
const PIECE: usize = 2_500;

/// The reply being read, stopped when dropped.
pub struct Reading {
    pub message: String,
    _task: Task<()>,
}

impl Shell {
    /// The button on a reply: reads it, or stops reading it.
    pub fn toggle_reading(&mut self, message: &str, cx: &mut Context<Self>) {
        let reading = self.voice.reading.as_ref().map(|reading| reading.message.as_str());
        if reading == Some(message) {
            return self.stop_reading(cx);
        }
        if let Some(reply) = self.transcript.read(cx).reply_text(message) {
            self.read_aloud(message.to_string(), &reply, cx);
        }
    }

    /// Reads the reply that just ended `session`'s turn, when the user wants every reply read.
    pub fn read_finished(&mut self, session: &str, cx: &mut Context<Self>) {
        let voice = &self.prefs.voice;
        if !(voice.read_aloud && voice.read_all) || self.open_session(cx).as_deref() != Some(session) {
            return;
        }
        let finished = self.transcript.read(cx).finished_reply();
        if let Some((message, reply)) = finished
            && !speakable::prose(&reply).is_empty()
        {
            self.read_aloud(message, &reply, cx);
        }
    }

    pub fn stop_reading(&mut self, cx: &mut Context<Self>) {
        if self.voice.reading.take().is_some() {
            self.share_voice(cx);
        }
    }

    fn read_aloud(&mut self, message: String, reply: &str, cx: &mut Context<Self>) {
        let pieces = speakable::pieces(&speakable::prose(reply), PIECE);
        if pieces.is_empty() {
            return self.fail_with(t("drift.voice.read.empty").into(), cx);
        }
        let prefs = &self.prefs.voice;
        let voice = prefs.voices.get(&prefs.speech).cloned();
        let speaker = (prefs.speech.clone(), voice);
        let client = self.client.clone();
        let task = cx.spawn(async move |this, cx| {
            let spoken = match speaker.0.as_str() {
                LOCAL => say(pieces, speaker.1, cx).await,
                _ => play(pieces, speaker, client, cx).await,
            };
            this.update(cx, |shell, cx| {
                shell.stop_reading(cx);
                if let Err(error) = spoken {
                    shell.fail_with(error, cx);
                }
            })
            .ok();
        });
        self.voice.reading = Some(Reading { message, _task: task });
        self.share_voice(cx);
    }
}

async fn say(pieces: Vec<String>, voice: Option<String>, cx: &AsyncApp) -> Result<(), String> {
    for piece in pieces {
        let voice = voice.clone();
        cx.background_executor()
            .spawn(async move { sound::say(&piece, voice.as_deref()).await })
            .await?;
    }
    Ok(())
}

/// Each piece is asked for while the one before it plays, so a long reply has no gaps.
async fn play(
    pieces: Vec<String>,
    (provider, voice): (String, Option<String>),
    client: Client,
    cx: &AsyncApp,
) -> Result<(), String> {
    let mut asked = pieces.into_iter().map(|text| {
        let speech = Speech {
            provider: provider.clone(),
            text,
            voice: voice.clone(),
        };
        let client = client.clone();
        cx.background_executor()
            .spawn(async move { client.speak(&speech).await })
    });
    let mut next = asked.next();
    while let Some(piece) = next {
        let spoken = piece.await.map_err(|error| error.to_string())?;
        next = asked.next();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&spoken.audio)
            .map_err(|_| t("drift.voice.read.playback").to_string())?;
        cx.background_executor()
            .spawn(async move { sound::play(bytes, &spoken.mime).await })
            .await?;
    }
    Ok(())
}
