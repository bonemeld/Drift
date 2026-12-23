//! The sounds an alert can play: the ones Drift ships, and one of the user's own.

use std::path::Path;

/// The groups the shipped sounds come in: the group's name, the sounds' own, and how many there are.
pub const GROUPS: [(&str, &str, usize); 5] = [
    ("drift.sound.group.alerts", "alert", 10),
    ("drift.sound.group.information", "bip-bop", 10),
    ("drift.sound.group.mechanical", "staplebops", 7),
    ("drift.sound.group.failure", "nope", 12),
    ("drift.sound.group.success", "yup", 6),
];
/// The id of the user's own sound.
pub const CUSTOM: &str = "custom";
/// The largest file taken as a sound.
pub const MAX_BYTES: u64 = 1024 * 1024;

#[derive(rust_embed::RustEmbed)]
#[folder = "../../src/assets/audio"]
struct Shipped;

/// The id of the `index`th sound of a group, from one.
pub fn id(name: &str, index: usize) -> String {
    format!("{name}-{index:02}")
}

/// A shipped sound's file.
pub fn shipped(id: &str) -> Option<Vec<u8>> {
    Shipped::get(&format!("{id}.aac")).map(|file| file.data.into_owned())
}

/// The media type of a sound file by its name; `None` for a file that is not one.
pub fn mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "aac" => "audio/aac",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        _ => return None,
    })
}

/// Plays a sound to its end; dropped sooner, it stops.
#[cfg(windows)]
pub async fn play(bytes: Vec<u8>, mime: &'static str) -> Result<(), String> {
    let (player, mut over) = native::start(&bytes, mime).map_err(|error| error.to_string())?;
    let ended = over.recv().await.unwrap_or(Ok(()));
    player.Close().map_err(|error| error.to_string())?;
    ended
}

#[cfg(not(windows))]
pub async fn play(_: Vec<u8>, _: &'static str) -> Result<(), String> {
    Err("no sound player on this platform".into())
}

#[cfg(windows)]
mod native {
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::core::Result;

    use crate::winrt;

    type Over = UnboundedReceiver<std::result::Result<(), String>>;

    /// A player already playing, and word of when it stops.
    pub fn start(bytes: &[u8], mime: &str) -> Result<(MediaPlayer, Over)> {
        winrt::ready();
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
        player.SetSource(&MediaSource::CreateFromStream(&winrt::stream(bytes)?, &mime.into())?)?;
        player.Play()?;
        Ok((player, over))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_sound_ships_and_is_named() {
        for (group, name, count) in GROUPS {
            assert!(crate::i18n::find(group).is_some(), "{group}");
            for index in 1..=count {
                let id = id(name, index);
                assert!(shipped(&id).is_some_and(|bytes| !bytes.is_empty()), "{id}");
                let label = format!("sound.option.{}", id.replace('-', ""));
                assert!(crate::i18n::find(&label).is_some(), "{label}");
            }
        }
    }

    #[test]
    fn only_audio_files_are_sounds() {
        assert_eq!(mime(Path::new("C:/a/Ding.MP3")), Some("audio/mpeg"));
        assert_eq!(mime(Path::new("notes.txt")), None);
    }
}
