//! What each route takes of audio and video sent inside a request, from its own documentation (`docs/attachments.md`). A
//! route not here, or a model whose entry lists neither, gets a file's path.

use drift_types::media::{Kind, MOST_KEPT, MediaRule};

use crate::makers::{Maker, maker};

const MB: u64 = 1_000_000;

const GEMINI_AUDIO: &[&str] = &[
    "audio/wav",
    "audio/mpeg",
    "audio/aiff",
    "audio/aac",
    "audio/ogg",
    "audio/flac",
    "audio/mp4",
    "audio/webm",
];
/// Kimi takes the same ones.
const GEMINI_VIDEO: &[&str] = &[
    "video/mp4",
    "video/mpeg",
    "video/mov",
    "video/avi",
    "video/x-flv",
    "video/webm",
    "video/wmv",
    "video/3gpp",
];
const COMMON_AUDIO: &[&str] = &["audio/wav", "audio/mpeg"];
const COMMON_VIDEO: &[&str] = &["video/mp4", "video/mpeg", "video/mov", "video/webm"];

/// Kimi counts every video of a request together.
const KIMI_TOGETHER: u64 = 500;
/// DashScope takes less than 10 MB of base64.
const QWEN_SIZE: u64 = 7_400_000;

/// How a kind's rule reads where the route says no more: `size` for a file, `request` for all of a request's files.
fn plain(kind: Kind, mimes: &[&str], size: u64, request: u64) -> MediaRule {
    MediaRule {
        mimes: mimes.iter().map(ToString::to_string).collect(),
        size: size.min(MOST_KEPT),
        request,
        seconds: None,
        together: None,
        count: None,
        tokens_per_second: match kind {
            Kind::Audio => 32,
            Kind::Video => 300,
        },
    }
}

/// What the route `provider` takes of `kind`, for a model of `family` its entry says takes it.
pub(super) fn rule(provider: &str, family: &str, kind: Kind) -> Option<MediaRule> {
    match (provider, kind) {
        ("google", _) => Some(gemini(kind, MOST_KEPT, 95 * MB)),
        ("google-vertex", _) => Some(gemini(kind, 14 * MB, 19 * MB)),
        ("openai", Kind::Audio) => Some(MediaRule {
            seconds: Some(20 * 60),
            tokens_per_second: 10,
            ..plain(
                kind,
                &["audio/wav", "audio/mpeg", "audio/mp4", "audio/webm", "audio/ogg"],
                39 * MB,
                52 * MB,
            )
        }),
        ("openrouter", _) => Some(openrouter(family, kind)),
        _ => made(maker(provider)?, kind),
    }
}

fn gemini(kind: Kind, size: u64, request: u64) -> MediaRule {
    let mimes = match kind {
        Kind::Audio => GEMINI_AUDIO,
        Kind::Video => GEMINI_VIDEO,
    };
    MediaRule {
        count: (kind == Kind::Video).then_some(10),
        ..plain(kind, mimes, size, request)
    }
}

fn made(maker: Maker, kind: Kind) -> Option<MediaRule> {
    Some(match (maker, kind) {
        (Maker::Moonshot, Kind::Video) => MediaRule {
            together: Some(KIMI_TOGETHER),
            ..plain(kind, GEMINI_VIDEO, MOST_KEPT, 95 * MB)
        },
        (Maker::MiniMax, Kind::Video) => MediaRule {
            seconds: Some(30 * 60),
            count: Some(20),
            ..plain(
                kind,
                &["video/mp4", "video/avi", "video/mov", "video/x-matroska"],
                50 * MB,
                120 * MB,
            )
        },
        (Maker::Alibaba, _) => {
            let mimes = match kind {
                Kind::Audio => &["audio/wav", "audio/mpeg", "audio/aac"][..],
                Kind::Video => &[
                    "video/mp4",
                    "video/avi",
                    "video/x-matroska",
                    "video/mov",
                    "video/x-flv",
                    "video/wmv",
                ],
            };
            MediaRule {
                seconds: Some(20 * 60),
                ..plain(kind, mimes, QWEN_SIZE, 28 * MB)
            }
        }
        (Maker::Zai, Kind::Video) => plain(kind, &["video/mp4", "video/x-matroska", "video/mov"], 20 * MB, 28 * MB),
        (Maker::Meta, Kind::Audio) => plain(kind, COMMON_AUDIO, 37 * MB, 50 * MB),
        (Maker::Meta, Kind::Video) => plain(kind, &["video/mp4"], 37 * MB, 50 * MB),
        _ => return None,
    })
}

/// OpenRouter names no limits of its own; a maker's still hold behind it.
fn openrouter(family: &str, kind: Kind) -> MediaRule {
    let of = |maker: &str| family.starts_with(maker);
    let mimes = match kind {
        Kind::Audio if of("gemini") => GEMINI_AUDIO,
        Kind::Audio => COMMON_AUDIO,
        Kind::Video => COMMON_VIDEO,
    };
    let size = if of("qwen") { QWEN_SIZE } else { 20 * MB };
    MediaRule {
        together: of("kimi").then_some(KIMI_TOGETHER),
        ..plain(kind, mimes, size, 28 * MB)
    }
}

/// What a model of the user's own provider takes when their config says it takes `kind`: the forms Chat Completions
/// servers agree on.
pub(super) fn own(kind: Kind) -> MediaRule {
    openrouter("", kind)
}
