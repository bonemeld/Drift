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
pub const MAX_BYTES: usize = 1024 * 1024;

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

/// A voice of this computer's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Speaker {
    pub id: String,
    pub name: String,
    pub language: String,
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
