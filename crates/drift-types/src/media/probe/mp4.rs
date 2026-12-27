//! MP4, MOV, M4A and 3GP: boxes in boxes.

use std::io::{Read, Seek};
use std::ops::Range;

use super::{Probe, Source, millis};

/// More boxes than any real file has side by side.
const MOST_BOXES: usize = 4096;

type Boxed = ([u8; 4], Range<u64>);

/// The boxes in `within`, each by its name and where its content is.
fn boxes(source: &mut Source<impl Read + Seek>, within: Range<u64>) -> Vec<Boxed> {
    let mut found = Vec::new();
    let mut at = within.start;
    while at + 8 <= within.end && found.len() < MOST_BOXES {
        let Some(short) = source.be32(at) else { break };
        let Some(name) = source.bytes(at + 4) else { break };
        let (header, size) = match short {
            0 => (8, within.end - at),
            1 => (16, source.be64(at + 8).unwrap_or(0)),
            size => (8, size.into()),
        };
        if size < header {
            break;
        }
        let end = at.saturating_add(size).min(within.end);
        found.push((name, at + header..end));
        at = end;
    }
    found
}

fn named(boxes: &[Boxed], name: &[u8; 4]) -> Option<Range<u64>> {
    boxes
        .iter()
        .find(|(boxed, _)| boxed == name)
        .map(|(_, content)| content.clone())
}

pub(super) fn read(source: &mut Source<impl Read + Seek>) -> Option<Probe> {
    let brand: [u8; 4] = match source.bytes(4)? {
        [b'f', b't', b'y', b'p'] => source.bytes(8)?,
        _ => *b"qt  ",
    };
    // Pictures come in the same boxes.
    if matches!(
        &brand,
        b"heic" | b"heix" | b"heif" | b"mif1" | b"msf1" | b"avif" | b"avis"
    ) {
        return None;
    }

    let top = boxes(source, 0..source.len);
    let Some(movie) = named(&top, b"moov") else {
        return Some(Probe {
            mime: mime(brand, true),
            millis: None,
        });
    };
    let movie = boxes(source, movie);
    let tracks: Vec<_> = movie.iter().filter(|(name, _)| name == b"trak").cloned().collect();
    let pictured = tracks.into_iter().any(|(_, track)| shows(source, track));

    Some(Probe {
        mime: mime(brand, pictured),
        millis: length(source, &movie),
    })
}

fn mime(brand: [u8; 4], pictured: bool) -> &'static str {
    match &brand {
        b"M4A " | b"M4B " | b"M4P " => "audio/mp4",
        _ if !pictured => "audio/mp4",
        b"qt  " => "video/mov",
        [b'3', b'g', ..] => "video/3gpp",
        _ => "video/mp4",
    }
}

/// Whether a track is one of pictures.
fn shows(source: &mut Source<impl Read + Seek>, track: Range<u64>) -> bool {
    let track = boxes(source, track);
    let Some(media) = named(&track, b"mdia") else {
        return false;
    };
    let media = boxes(source, media);
    named(&media, b"hdlr").and_then(|handler| source.bytes(handler.start + 8)) == Some(*b"vide")
}

/// The movie header's length, or for a file written in fragments the one its extension names.
fn length(source: &mut Source<impl Read + Seek>, movie: &[Boxed]) -> Option<u64> {
    let header = named(movie, b"mvhd")?.start;
    let [version] = source.bytes(header)?;
    let (rate, units) = match version {
        0 => (source.be32(header + 12)?, wide(source.be32(header + 16)?)),
        _ => (source.be32(header + 20)?, source.be64(header + 24)?),
    };
    if units > 0 && units < u64::MAX {
        return millis(units, rate.into());
    }

    let extends = boxes(source, named(movie, b"mvex")?);
    let header = named(&extends, b"mehd")?.start;
    let units = match source.bytes(header)? {
        [0] => wide(source.be32(header + 4)?),
        _ => source.be64(header + 4)?,
    };
    millis(units, rate.into())
}

/// A 32-bit length, whose all ones mean it is not known.
fn wide(units: u32) -> u64 {
    match units {
        u32::MAX => 0,
        units => units.into(),
    }
}
