//! What an audio or video file is and how long it plays, from its own bytes: only its headers are read, however large
//! it is.

mod audio;
mod matroska;
mod mp4;

use std::io::{Read, Seek, SeekFrom};

/// A file's type, as providers name it, and how long it plays where it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    pub mime: &'static str,
    pub millis: Option<u64>,
}

/// Reads `file`; none when it is neither audio nor video.
pub fn probe(file: &mut (impl Read + Seek)) -> Option<Probe> {
    let len = file.seek(SeekFrom::End(0)).ok()?;
    let mut source = Source { file, len };
    let head: [u8; 16] = source.bytes(0)?;
    let named = |mime, millis| Some(Probe { mime, millis });

    match &head {
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => named("audio/wav", audio::wav(&mut source)),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'A', b'V', b'I', b' ', ..] => named("video/avi", avi(&mut source)),
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', b'F' | b'C', ..] => {
            named("audio/aiff", audio::aiff(&mut source))
        }
        [b'f', b'L', b'a', b'C', ..] => named("audio/flac", audio::flac(&mut source)),
        [b'O', b'g', b'g', b'S', ..] => audio::ogg(&mut source),
        [b'F', b'L', b'V', 1, ..] => named("video/x-flv", flv(&mut source)),
        [0x1A, 0x45, 0xDF, 0xA3, ..] => matroska::read(&mut source),
        [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, ..] => named("video/wmv", asf(&mut source)),
        [0, 0, 1, 0xBA, ..] => named("video/mpeg", None),
        [_, _, _, _, name @ ..]
            if [b"ftyp", b"moov", b"mdat", b"wide"]
                .iter()
                .any(|own| name.starts_with(*own)) =>
        {
            mp4::read(&mut source)
        }
        _ => audio::framed(&mut source),
    }
}

struct Source<'a, F> {
    file: &'a mut F,
    len: u64,
}

impl<F: Read + Seek> Source<'_, F> {
    fn bytes<const N: usize>(&mut self, at: u64) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        self.file.seek(SeekFrom::Start(at)).ok()?;
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    /// Up to `most` bytes from `at`.
    fn some(&mut self, at: u64, most: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        if self.file.seek(SeekFrom::Start(at)).is_ok() {
            self.file.by_ref().take(most).read_to_end(&mut bytes).ok();
        }
        bytes
    }

    fn be32(&mut self, at: u64) -> Option<u32> {
        self.bytes(at).map(u32::from_be_bytes)
    }

    fn le32(&mut self, at: u64) -> Option<u32> {
        self.bytes(at).map(u32::from_le_bytes)
    }

    fn be64(&mut self, at: u64) -> Option<u64> {
        self.bytes(at).map(u64::from_be_bytes)
    }

    fn le64(&mut self, at: u64) -> Option<u64> {
        self.bytes(at).map(u64::from_le_bytes)
    }
}

/// `units` of which there are `per_second`, in milliseconds; none for nothing or no rate.
fn millis(units: u64, per_second: u64) -> Option<u64> {
    let millis = u128::from(units) * 1000 / u128::from(per_second.max(1));
    u64::try_from(millis)
        .ok()
        .filter(|millis| *millis > 0 && per_second > 0)
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|window| window == wanted)
}

fn avi(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    let frame_micros = u64::from(source.le32(32)?);
    let frames = u64::from(source.le32(48)?);
    millis(frames.checked_mul(frame_micros)?, 1_000_000)
}

/// The `duration` its first tag's metadata names, a number of seconds.
fn flv(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    let head = source.some(0, 4096);
    let at = find(&head, b"duration\0")? + 9;
    let seconds = f64::from_be_bytes(head.get(at..at + 8)?.try_into().ok()?);
    (seconds.is_finite() && seconds > 0.).then_some((seconds * 1000.) as u64)
}

/// The play duration of the file properties object, in 100 ns, less the preroll it counts in.
fn asf(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    const PROPERTIES: [u8; 16] = [
        0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
    ];
    let at = find(&source.some(0, 64 * 1024), &PROPERTIES)? as u64;
    let played = source.le64(at + 64)? / 10_000;
    let preroll = source.le64(at + 80)?;
    played.checked_sub(preroll).filter(|millis| *millis > 0)
}

#[cfg(test)]
pub mod tests;
