//! Audio on its own: WAV, AIFF, FLAC, Ogg, and the bare frames of MP3 and AAC.

use std::io::{Read, Seek};

use super::{Probe, Source, millis};

/// More chunks than any real file has before its samples.
const MOST_CHUNKS: usize = 1024;
/// How many AAC frames are looked at for how long the others are.
const AAC_FRAMES: u64 = 256;

pub(super) fn wav(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    let mut at = 12;
    let mut rate = None;
    for _ in 0..MOST_CHUNKS {
        let name: [u8; 4] = source.bytes(at)?;
        let size = source.le32(at + 4)?;
        match &name {
            b"fmt " => rate = source.le32(at + 16),
            b"data" => {
                // A recording that was streamed says nothing or everything.
                let rest = source.len - at - 8;
                let size = match size {
                    0 | u32::MAX => rest,
                    size => u64::from(size).min(rest),
                };
                return millis(size, rate?.into());
            }
            _ => {}
        }
        at += 8 + u64::from(size) + u64::from(size % 2);
    }
    None
}

pub(super) fn aiff(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    let mut at = 12;
    for _ in 0..MOST_CHUNKS {
        let name: [u8; 4] = source.bytes(at)?;
        let size = source.be32(at + 4)?;
        if &name == b"COMM" {
            let frames = source.be32(at + 10)?;
            // The rate is an 80-bit float: an exponent, then a 64-bit mantissa.
            let exponent = i32::from(source.bytes(at + 16).map(u16::from_be_bytes)? & 0x7FFF) - 16383;
            let rate = source.be64(at + 18)? as f64 * 2f64.powi(exponent - 63);
            return millis(frames.into(), rate as u64);
        }
        at += 8 + u64::from(size) + u64::from(size % 2);
    }
    None
}

pub(super) fn flac(source: &mut Source<impl Read + Seek>) -> Option<u64> {
    let packed = source.be64(18)?;
    millis(packed & 0xF_FFFF_FFFF, packed >> 44)
}

/// Opus, Vorbis or anything else in Ogg: its last page says how much was played.
pub(super) fn ogg(source: &mut Source<impl Read + Seek>) -> Option<Probe> {
    const TAIL: u64 = 128 * 1024;
    let [segments] = source.bytes(26)?;
    let first = 27 + u64::from(segments);
    let head = source.some(first, 16);
    if head.starts_with(b"\x80theora") {
        return Some(Probe {
            mime: "video/ogg",
            millis: None,
        });
    }
    let (rate, skipped) = match &head[..] {
        [b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', _, _, low, high, ..] => {
            (48_000, u16::from_le_bytes([*low, *high]).into())
        }
        [1, b'v', b'o', b'r', b'b', b'i', b's', ..] => (source.le32(first + 12)?.into(), 0),
        _ => (0, 0),
    };
    let tail_at = source.len.saturating_sub(TAIL);
    let tail = source.some(tail_at, TAIL);
    let last = tail.windows(4).rposition(|window| window == b"OggS");
    let played = last.and_then(|last| source.le64(tail_at + last as u64 + 6));

    Some(Probe {
        mime: "audio/ogg",
        millis: played
            .and_then(|played| played.checked_sub(skipped))
            .and_then(|played| millis(played, rate)),
    })
}

/// MP3 or AAC, after any ID3 tag.
pub(super) fn framed(source: &mut Source<impl Read + Seek>) -> Option<Probe> {
    let head: [u8; 10] = source.bytes(0)?;
    let tagged = head.starts_with(b"ID3");
    let start = match tagged {
        true => {
            10 + head[6..]
                .iter()
                .fold(0, |size, byte| size << 7 | u64::from(byte & 0x7F))
        }
        false => 0,
    };
    if let Some(frame) = Mp3::at(source, start) {
        // Without a tag, one frame's few bits could be chance; a second right behind it is not.
        if tagged || Mp3::at(source, start + frame.len).is_some() {
            return Some(Probe {
                mime: "audio/mpeg",
                millis: frame.length(source, start),
            });
        }
    }
    let (first, rate) = adts(source, start)?;
    adts(source, start + first)?;
    Some(Probe {
        mime: "audio/aac",
        millis: aac_length(source, start, rate),
    })
}

struct Mp3 {
    len: u64,
    bits_per_second: u64,
    rate: u64,
    samples: u64,
    /// Where the frame's own information ends, and a Xing header would begin.
    side: u64,
}

impl Mp3 {
    fn at(source: &mut Source<impl Read + Seek>, at: u64) -> Option<Self> {
        const FIRST: [u64; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
        const SECOND: [u64; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        const RATES: [u64; 3] = [44_100, 48_000, 32_000];
        let [sync, kind, rates, channels] = source.bytes(at)?;
        // Eleven bits of sync, then the version, then the layer: only the third is MP3.
        if sync != 0xFF || kind & 0xE0 != 0xE0 || kind & 0x06 != 0x02 {
            return None;
        }
        let (first, slower) = match kind >> 3 & 3 {
            3 => (true, 1),
            2 => (false, 2),
            0 => (false, 4),
            _ => return None,
        };
        let table = if first { FIRST } else { SECOND };
        let bits_per_second = *table.get(usize::from(rates >> 4)).filter(|rate| **rate > 0)? * 1000;
        let rate = *RATES.get(usize::from(rates >> 2 & 3))? / slower;
        let samples = if first { 1152 } else { 576 };
        let side = match (first, channels >> 6 == 3) {
            (true, false) => 32,
            (true, true) | (false, false) => 17,
            (false, true) => 9,
        };

        Some(Self {
            len: samples / 8 * bits_per_second / rate + u64::from(rates >> 1 & 1),
            bits_per_second,
            rate,
            samples,
            side,
        })
    }

    /// From the count of frames an encoder left in the first one, else from the bit rate.
    fn length(&self, source: &mut Source<impl Read + Seek>, start: u64) -> Option<u64> {
        let xing = start + 4 + self.side;
        let counted = source
            .bytes(xing)
            .is_some_and(|name: [u8; 4]| matches!(&name, b"Xing" | b"Info"))
            && source.be32(xing + 4).is_some_and(|flags| flags & 1 == 1);
        let frames = if counted {
            source.be32(xing + 8)
        } else if source.bytes(start + 36) == Some(*b"VBRI") {
            source.be32(start + 50)
        } else {
            None
        };
        match frames {
            Some(frames) => millis(u64::from(frames) * self.samples, self.rate),
            None => millis((source.len - start) * 8, self.bits_per_second),
        }
    }
}

/// The AAC frame at `at`: its length and sample rate.
fn adts(source: &mut Source<impl Read + Seek>, at: u64) -> Option<(u64, u64)> {
    const RATES: [u64; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350,
    ];
    let [sync, kind, rate, high, middle, low] = source.bytes(at)?;
    if sync != 0xFF || kind & 0xF6 != 0xF0 {
        return None;
    }
    let len = u64::from(high & 3) << 11 | u64::from(middle) << 3 | u64::from(low >> 5);
    let rate = *RATES.get(usize::from(rate >> 2 & 15))?;
    (len > 7).then_some((len, rate))
}

fn aac_length(source: &mut Source<impl Read + Seek>, start: u64, rate: u64) -> Option<u64> {
    let mut at = start;
    let mut frames = 0;
    while let Some((len, _)) = adts(source, at).filter(|_| frames < AAC_FRAMES) {
        at += len;
        frames += 1;
    }
    let all = (source.len - start) * frames / (at - start).max(1);
    millis(all * 1024, rate)
}
