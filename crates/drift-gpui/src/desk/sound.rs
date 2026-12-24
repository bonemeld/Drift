//! Sound through Windows: its player plays files, and its voices speak.

use crate::sound::Speaker;

/// Plays a sound to its end; dropped sooner, it stops.
#[cfg(windows)]
pub async fn play(bytes: Vec<u8>, mime: &str) -> Result<(), String> {
    ended(native::file(&bytes, mime)).await
}

/// Speaks `text` in the voice asked for, or the system's own choice when it is gone; dropped sooner, it stops.
#[cfg(windows)]
pub async fn say(text: &str, voice: Option<&str>) -> Result<(), String> {
    if speakers().await.is_empty() {
        return Err(crate::i18n::t("drift.voice.read.noLocalVoice").into());
    }
    ended(native::speech(text, voice)).await
}

#[cfg(windows)]
async fn ended(source: windows::core::Result<windows::Media::Core::MediaSource>) -> Result<(), String> {
    let (_player, mut over) = source
        .and_then(|source| native::start(&source))
        .map_err(|error| error.to_string())?;
    over.recv().await.unwrap_or(Ok(()))
}

#[cfg(windows)]
pub async fn speakers() -> Vec<Speaker> {
    native::speakers().unwrap_or_default()
}

#[cfg(not(windows))]
pub async fn say(_: &str, _: Option<&str>) -> Result<(), String> {
    Err(crate::i18n::t("drift.voice.read.noLocalVoice").into())
}

#[cfg(not(windows))]
pub async fn speakers() -> Vec<Speaker> {
    Vec::new()
}

#[cfg(not(windows))]
pub async fn play(_: Vec<u8>, _: &str) -> Result<(), String> {
    Err("no sound player on this platform".into())
}

#[cfg(windows)]
mod native {
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::SpeechSynthesis::SpeechSynthesizer;
    use windows::core::Result;

    use crate::sound::Speaker;
    use crate::winrt;

    type Over = UnboundedReceiver<std::result::Result<(), String>>;

    /// Silent once dropped.
    pub struct Player(MediaPlayer);

    impl Drop for Player {
        fn drop(&mut self) {
            self.0.Close().ok();
        }
    }

    pub fn file(bytes: &[u8], mime: &str) -> Result<MediaSource> {
        winrt::ready();
        MediaSource::CreateFromStream(&winrt::stream(bytes)?, &mime.into())
    }

    pub fn speakers() -> Result<Vec<Speaker>> {
        winrt::ready();
        SpeechSynthesizer::AllVoices()?
            .into_iter()
            .map(|voice| {
                Ok(Speaker {
                    id: voice.Id()?.to_string(),
                    name: voice.DisplayName()?.to_string(),
                    language: voice.Language()?.to_string(),
                })
            })
            .collect()
    }

    pub fn speech(text: &str, voice: Option<&str>) -> Result<MediaSource> {
        winrt::ready();
        let speaker = SpeechSynthesizer::new()?;
        for known in SpeechSynthesizer::AllVoices()? {
            if voice.is_some_and(|voice| known.Id().is_ok_and(|id| id == voice)) {
                speaker.SetVoice(&known)?;
            }
        }
        let spoken = speaker.SynthesizeTextToStreamAsync(&text.into())?.join()?;
        MediaSource::CreateFromStream(&spoken, &spoken.ContentType()?)
    }

    /// A player already playing, and word of when it stops.
    pub fn start(source: &MediaSource) -> Result<(Player, Over)> {
        let (said, over) = unbounded_channel();
        let failed = said.clone();
        let player = MediaPlayer::new()?;
        // Without this the keyboard's media keys and the volume flyout would show the alert as music.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            said.send(Ok(())).ok();
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::new(
            move |_, why: windows::core::Ref<'_, windows::Media::Playback::MediaPlayerFailedEventArgs>| {
                let why = why.ok().and_then(|why| why.ErrorMessage());
                failed
                    .send(Err(why.map_or_else(|error| error.to_string(), |why| why.to_string())))
                    .ok();
                Ok(())
            },
        ))?;
        // A snapshot is taken on a desk where someone works.
        #[cfg(feature = "snapshot")]
        player.SetIsMuted(true)?;
        player.SetSource(source)?;
        player.Play()?;
        Ok((Player(player), over))
    }
}
