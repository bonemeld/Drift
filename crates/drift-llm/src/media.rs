//! Audio and video of a request: sent whole to a model that takes them within its limits, and otherwise named by path,
//! with the reason, for the model to work on with its tools.

use base64::Engine as _;
use drift_types::catalog::Model;
use drift_types::media::{Carried, Facts, Kind, Media, Refusal};

use super::{Attached, Block, ChatMessage};

/// Settles every audio and video file, newest first, beside the `sent` base64 bytes of images and PDFs. `load` reads a
/// kept file by its hash.
pub(super) fn prepare(
    messages: &mut [ChatMessage],
    model: &Model,
    sent: usize,
    load: impl Fn(&str) -> Option<Vec<u8>>,
) {
    let mut carried = Carried::default();
    carried.data = sent as u64;

    for message in messages.iter_mut().rev() {
        if !message.blocks.iter().any(|block| matches!(block, Block::Media(_))) {
            continue;
        }
        let mut settled = Vec::new();
        for block in std::mem::take(&mut message.blocks).into_iter().rev() {
            let Block::Media(file) = block else {
                settled.push(block);
                continue;
            };
            let (line, file) = settle(*file, model, &mut carried, &load);
            settled.push(Block::Text(line));
            settled.extend(file.map(|file| Block::Media(Box::new(file))));
        }
        settled.reverse();
        message.blocks = settled;
    }
}

/// The line that names a file, and the file itself with its bytes when the model gets it.
fn settle(
    mut file: Attached,
    model: &Model,
    carried: &mut Carried,
    load: &impl Fn(&str) -> Option<Vec<u8>>,
) -> (String, Option<Attached>) {
    let kind = if file.is_video() { Kind::Video } else { Kind::Audio };
    let about = format!("{} ({})", file.name, about(&file.mime, &file.media));
    let named = |why: String| {
        let line = format!(
            "[The user attached {}: {about}. You get its path and not the file itself, because {why}. It is at {}. \
             Work on it there with your tools, for example ffprobe and ffmpeg where they are installed.]",
            kind.name(),
            file.path
        );
        (line, None)
    };

    let before = *carried;
    let facts = Facts {
        mime: &file.mime,
        size: file.media.size,
        millis: file.media.millis,
    };
    let taken = match file.refused {
        true => Err(Refusal::Refused),
        false => model.take_media(facts, carried),
    };
    if let Err(refusal) = taken {
        return named(reason(refusal, kind, &file.mime, &model.name));
    }

    // A prompt is answered before its files are kept, so the file itself stands in until then.
    let kept = file.media.hash.as_deref().and_then(load);
    let bytes = kept.or_else(|| std::fs::read(&file.path).ok());
    let Some(bytes) = bytes.filter(|bytes| bytes.len() as u64 == file.media.size) else {
        *carried = before;
        return named("its data could not be read".into());
    };
    file.base64 = base64::engine::general_purpose::STANDARD.encode(bytes);

    let line = format!("[The {} above is {about}, also at {}.]", kind.name(), file.path);
    (line, Some(file))
}

fn about(mime: &str, media: &Media) -> String {
    let length = media.millis.map(|millis| length(millis / 1000));
    let parts = [Some(mime.to_string()), Some(size(media.size)), length];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1_000_000.),
    }
}

fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {seconds} s"),
        _ => format!("{hours} h {minutes} min"),
    }
}

fn reason(refusal: Refusal, kind: Kind, mime: &str, model: &str) -> String {
    let kind = kind.name();
    match refusal {
        Refusal::Kind => format!("{model} takes no {kind}"),
        Refusal::Format => format!("{model} takes no {mime}"),
        Refusal::Size(most) => format!("it is over the {} one {kind} file may be", size(most)),
        Refusal::Length(most) => format!("it is over the {} {model} takes of {kind}", length(most)),
        Refusal::UnknownLength => format!("{model} limits how long {kind} may be and the file does not say its length"),
        Refusal::Room => "the request's other files leave no room for it".into(),
        Refusal::Context => format!("it would fill too much of {model}'s context"),
        Refusal::Refused => format!("{model}'s provider refused it"),
    }
}

/// What stands for a file in a summary, which carries none.
pub fn mention(file: &Attached) -> String {
    format!(
        "[{} was attached here: {}, at {}]",
        if file.is_video() { "a video" } else { "audio" },
        file.name,
        file.path
    )
}

/// A file of `mime` as a user's message, its bytes being `abc`.
#[cfg(test)]
pub(crate) fn attached(mime: &str) -> ChatMessage {
    let file = Attached {
        mime: mime.into(),
        name: "a".into(),
        path: "C:/a".into(),
        media: Media::default(),
        refused: false,
        base64: "YWJj".into(),
    };
    ChatMessage {
        role: crate::Role::User,
        blocks: vec![Block::Media(Box::new(file))],
    }
}
