//! WebM and Matroska: elements in elements, each an id, a size and its content.

use std::io::{Read, Seek};
use std::ops::Range;

use super::{Probe, Source, find};

const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CLUSTER: u32 = 0x1F43_B675;
const TRACK: u32 = 0xAE;
const TRACK_TYPE: u32 = 0x83;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
/// More elements than any real file has before its first cluster.
const MOST_ELEMENTS: usize = 1024;

/// The element at `at`: its id and where its content is.
fn element(source: &mut Source<impl Read + Seek>, at: u64, end: u64) -> Option<(u32, Range<u64>)> {
    let [first] = source.bytes(at)?;
    let id_len = u64::from(first.leading_zeros()) + 1;
    if id_len > 4 {
        return None;
    }
    let id = number(source, at, id_len)?;
    let [first] = source.bytes(at + id_len)?;
    let size_len = u64::from(first.leading_zeros()) + 1;
    if size_len > 8 {
        return None;
    }
    let unknown = (1u64 << (7 * size_len)) - 1;
    let size = number(source, at + id_len, size_len)? & unknown;
    let start = at + id_len + size_len;
    let stop = match size == unknown {
        true => end,
        false => start.saturating_add(size).min(end),
    };
    Some((u32::try_from(id).ok()?, start..stop))
}

fn number(source: &mut Source<impl Read + Seek>, at: u64, len: u64) -> Option<u64> {
    let bytes = source.some(at, len);
    (bytes.len() as u64 == len).then(|| bytes.iter().fold(0, |number, byte| number << 8 | u64::from(*byte)))
}

/// The elements in `within`, up to the first cluster of what is played.
fn elements(source: &mut Source<impl Read + Seek>, within: Range<u64>) -> Vec<(u32, Range<u64>)> {
    let mut found = Vec::new();
    let mut at = within.start;
    while at < within.end && found.len() < MOST_ELEMENTS {
        let Some((id, content)) = element(source, at, within.end) else {
            break;
        };
        if id == CLUSTER {
            break;
        }
        at = content.end;
        found.push((id, content));
    }
    found
}

pub(super) fn read(source: &mut Source<impl Read + Seek>) -> Option<Probe> {
    let webm = find(&source.some(0, 64), b"webm").is_some();
    let top = elements(source, 0..source.len);
    let segment = top.into_iter().find(|(id, _)| *id == SEGMENT)?.1;
    let inside = elements(source, segment);
    let content = |wanted| inside.iter().find(|(id, _)| *id == wanted).map(|(_, at)| at.clone());

    let tracks = content(TRACKS)
        .map(|tracks| elements(source, tracks))
        .unwrap_or_default();
    let pictured = tracks
        .into_iter()
        .filter(|(id, _)| *id == TRACK)
        .any(|(_, track)| shows(source, track));
    let mime = match (webm, pictured) {
        (true, true) => "video/webm",
        (true, false) => "audio/webm",
        (false, true) => "video/x-matroska",
        (false, false) => "audio/x-matroska",
    };

    Some(Probe {
        mime,
        millis: content(INFO).and_then(|info| length(source, info)),
    })
}

fn shows(source: &mut Source<impl Read + Seek>, track: Range<u64>) -> bool {
    elements(source, track)
        .into_iter()
        .any(|(id, content)| id == TRACK_TYPE && source.bytes(content.start) == Some([1]))
}

fn length(source: &mut Source<impl Read + Seek>, info: Range<u64>) -> Option<u64> {
    let mut scale = 1_000_000;
    let mut length = None;
    for (id, content) in elements(source, info) {
        let len = content.end - content.start;
        match id {
            TIMESTAMP_SCALE if len <= 8 => scale = number(source, content.start, len)?,
            DURATION if len == 4 => {
                length = source
                    .bytes(content.start)
                    .map(|bytes| f32::from_be_bytes(bytes).into());
            }
            DURATION if len == 8 => length = source.bytes(content.start).map(f64::from_be_bytes),
            _ => {}
        }
    }
    let millis = length? * scale as f64 / 1_000_000.;
    (millis.is_finite() && millis >= 1.).then_some(millis as u64)
}
