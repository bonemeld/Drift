use std::io::Cursor;

use super::*;

/// Two seconds of each kind, as ffmpeg writes them.
macro_rules! sample {
    ($name:literal) => {
        include_bytes!(concat!("samples/", $name)).as_slice()
    };
}

/// A two-second MP4 with a picture and sound.
pub const CLIP: &[u8] = sample!("clip.mp4");
/// Two seconds of sound.
pub const SOUND: &[u8] = sample!("sound.wav");

fn read(bytes: &[u8]) -> Option<Probe> {
    probe(&mut Cursor::new(bytes))
}

#[test]
fn each_kind_is_named_and_measured() {
    for (name, bytes, mime) in [
        ("mp4", CLIP, "video/mp4"),
        ("mov", sample!("clip.mov"), "video/mov"),
        ("webm", sample!("clip.webm"), "video/webm"),
        ("mkv", sample!("clip.mkv"), "video/x-matroska"),
        ("avi", sample!("clip.avi"), "video/avi"),
        ("flv", sample!("clip.flv"), "video/x-flv"),
        ("wmv", sample!("clip.wmv"), "video/wmv"),
        ("m4a", sample!("sound.m4a"), "audio/mp4"),
        ("webm sound", sample!("sound.webm"), "audio/webm"),
        ("opus", sample!("sound.opus"), "audio/ogg"),
        ("ogg", sample!("sound.ogg"), "audio/ogg"),
        ("flac", sample!("sound.flac"), "audio/flac"),
        ("mp3", sample!("sound.mp3"), "audio/mpeg"),
        ("mp3 without a header", sample!("plain.mp3"), "audio/mpeg"),
        ("aac", sample!("sound.aac"), "audio/aac"),
        ("wav", SOUND, "audio/wav"),
    ] {
        let probe = read(bytes).unwrap_or_else(|| panic!("{name} is not known"));
        assert_eq!(probe.mime, mime, "{name}");
        let millis = probe.millis.unwrap_or_else(|| panic!("{name} has no length"));
        assert!((1800..=2300).contains(&millis), "{name} is {millis} ms long");
    }

    let aiff = read(sample!("sound.aiff")).unwrap();
    assert_eq!((aiff.mime, aiff.millis), ("audio/aiff", Some(500)));
}

#[test]
fn a_length_a_file_does_not_say_is_not_made_up() {
    let written_live = read(sample!("fragmented.mp4")).unwrap();
    let stream = read(sample!("clip.mpg")).unwrap();

    assert_eq!((written_live.mime, written_live.millis), ("video/mp4", None));
    assert_eq!((stream.mime, stream.millis), ("video/mpeg", None));
}

#[test]
fn nothing_else_is_taken_for_either() {
    let mut picture = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
    picture.resize(64, 0);
    let utf16: Vec<u8> = "\u{feff}hello there, all of you"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();

    for bytes in [
        &b"short"[..],
        b"fn main() { println!(\"hello\"); }",
        &picture,
        &utf16,
        &[0xFF; 64],
        &[0; 64],
    ] {
        assert_eq!(read(bytes), None, "{:?}", &bytes[..5]);
    }
}

#[test]
fn a_damaged_file_is_never_trusted_with_a_crash() {
    for bytes in [
        CLIP,
        SOUND,
        sample!("clip.mkv"),
        sample!("sound.mp3"),
        sample!("sound.ogg"),
        sample!("clip.wmv"),
    ] {
        for cut in (0..bytes.len()).step_by(37) {
            let _ = read(&bytes[..cut]);
        }
        for at in 0..bytes.len().min(2048) {
            let mut spoiled = bytes.to_vec();
            spoiled[at] = 0xFF;
            let _ = read(&spoiled);
        }
    }
}
