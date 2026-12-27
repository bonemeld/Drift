//! Audio and video put with a prompt: what a model takes of them, and why a file goes as its path instead.

pub mod probe;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::catalog::Model;

/// The largest file whose bytes are kept with its conversation, so a model can be sent it whole. A larger one stays
/// where it is and is only named.
pub const MOST_KEPT: u64 = 50_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Video,
}

impl Kind {
    pub fn of(mime: &str) -> Option<Self> {
        match mime.split_once('/')?.0 {
            "audio" => Some(Self::Audio),
            "video" => Some(Self::Video),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
        }
    }
}

/// What the engine keeps of an attached audio or video file, whose part's `url` is where the file is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    /// Names its bytes at `/blobs/{hash}`; none for a file too large to keep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    pub size: u64,
    /// How long it plays; none when the file does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub millis: Option<u64>,
    /// The models, as `provider/model`, whose provider refused it; they get its path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_by: Vec<String>,
}

/// What a model takes of audio or of video in one request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRule {
    pub mimes: Vec<String>,
    /// The largest file, in bytes.
    pub size: u64,
    /// The most data all of a request's files come to, as base64.
    pub request: u64,
    /// The longest file, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
    /// The longest all files of this kind come to together, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub together: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    pub tokens_per_second: u64,
}

/// Why a model gets a file's path instead of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Kind,
    Format,
    /// Over this many bytes.
    Size(u64),
    /// Over this many seconds.
    Length(u64),
    UnknownLength,
    /// The request's other files leave no room for it.
    Room,
    /// It would fill too much of the model's context.
    Context,
    /// The provider refused it before.
    Refused,
}

/// A file as a rule looks at it.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    pub mime: &'a str,
    pub size: u64,
    pub millis: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    millis: u64,
    count: u32,
}

/// What a request carries already.
#[derive(Clone, Copy, Debug, Default)]
pub struct Carried {
    /// Of every file, as base64.
    pub data: u64,
    tokens: u64,
    audio: Tally,
    video: Tally,
}

impl Carried {
    fn tally(&mut self, kind: Kind) -> &mut Tally {
        match kind {
            Kind::Audio => &mut self.audio,
            Kind::Video => &mut self.video,
        }
    }
}

/// How many bytes `size` bytes are as base64.
pub fn encoded(size: u64) -> u64 {
    size.div_ceil(3) * 4
}

/// A length guessed from the size, for a file that does not say: a song's and a phone video's usual rates.
fn usual_millis(kind: Kind, size: u64) -> u64 {
    match kind {
        Kind::Audio => size / 16,
        Kind::Video => size / 250,
    }
}

/// About how many tokens a file sent whole takes, where the model is not known.
pub fn tokens(mime: &str, media: &Media) -> usize {
    let (Some(kind), Some(_)) = (Kind::of(mime), &media.hash) else {
        return 0;
    };
    let millis = media.millis.unwrap_or_else(|| usual_millis(kind, media.size));
    let rate = match kind {
        Kind::Audio => 32,
        Kind::Video => 300,
    };
    usize::try_from(millis.saturating_mul(rate) / 1000).unwrap_or(usize::MAX)
}

impl Model {
    pub fn media_rule(&self, kind: Kind) -> Option<&MediaRule> {
        match kind {
            Kind::Audio => self.audio.as_ref(),
            Kind::Video => self.video.as_ref(),
        }
    }

    /// Whether a request that carries `carried` can carry `file` too, which it then does.
    pub fn take_media(&self, file: Facts, carried: &mut Carried) -> Result<(), Refusal> {
        let kind = Kind::of(file.mime).ok_or(Refusal::Kind)?;
        let rule = self.media_rule(kind).ok_or(Refusal::Kind)?;
        rule.fits(file)?;

        let millis = file.millis.unwrap_or_else(|| usual_millis(kind, file.size));
        let mut with = *carried;
        with.data += encoded(file.size);
        with.tokens += millis.saturating_mul(rule.tokens_per_second) / 1000;
        let tally = with.tally(kind);
        tally.millis += millis;
        tally.count += 1;
        let Tally { millis, count } = *tally;
        let over = |most: Option<u64>, now: u64| most.is_some_and(|most| now > most);
        if with.data > rule.request
            || over(rule.together.map(|seconds| seconds * 1000), millis)
            || over(rule.count.map(u64::from), count.into())
        {
            return Err(Refusal::Room);
        }
        // Half is left to the conversation and the reply.
        if self.limit.context > 0 && with.tokens > self.limit.context / 2 {
            return Err(Refusal::Context);
        }

        *carried = with;
        Ok(())
    }
}

impl MediaRule {
    /// Whether the model takes `file` on its own.
    fn fits(&self, file: Facts) -> Result<(), Refusal> {
        if !self.mimes.iter().any(|mime| mime == file.mime) {
            return Err(Refusal::Format);
        }
        if file.size > self.size {
            return Err(Refusal::Size(self.size));
        }
        let longest = self.seconds.into_iter().chain(self.together).min();
        match (longest, file.millis) {
            (Some(_), None) => Err(Refusal::UnknownLength),
            (Some(most), Some(millis)) if millis > most * 1000 => Err(Refusal::Length(most)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
