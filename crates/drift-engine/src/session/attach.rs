//! Prepares prompt files before admission, reading mentions only when the read tool needs no approval.
//! Text travels as text; images and PDFs require model support.
//! Audio and video are kept as files, which each request sends whole or names by path (`llm::media`).
//! Other unsupported files are refused with a reason rather than silently dropped.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use super::turn::TurnError;
use super::types::Part;
use crate::llm::catalog::Model;
use crate::permission::{Decision, Policy};
use crate::tool::encoding::{Encoding, decode};
use drift_types::media::{Kind, MOST_KEPT, Media, probe};

/// A mentioned file's text is cut here, with a note on where to read on.
const MAX_MENTION_BYTES: usize = crate::tool::spool::MAX_RESULT_BYTES;
const MAX_LISTED: usize = 1000;

/// What deciding about a prompt's files needs.
pub(crate) struct Attach<'a> {
    pub engine: &'a crate::Engine,
    pub session_id: &'a str,
    pub workspace: &'a Path,
    pub policy: &'a Policy,
    pub agent_policy: &'a Policy,
    /// The model the prompt will actually run on (for a steered prompt, the running turn's).
    pub model: &'a Model,
}

/// A prompt's parts ready to admit, and the mentions read in full: once admitted, those count as
/// read, so the model can edit them.
pub(crate) struct Prepared {
    pub parts: Vec<Part>,
    pub read: Vec<PathBuf>,
    /// The bytes of audio and video the prompt brought, for its message to keep.
    pub kept: Vec<Vec<u8>>,
}

/// Why a mentioned file could not be read; displayed unchanged beside the mention.
#[derive(Debug, thiserror::Error)]
enum MentionError {
    #[error("it does not exist")]
    Missing,
    #[error("it could not be read ({0})")]
    Read(std::io::Error),
    #[error("it is binary")]
    Binary,
}

impl Attach<'_> {
    pub(crate) fn prepare(&self, parts: Vec<Part>) -> Result<Prepared, TurnError> {
        let mut prepared = Prepared {
            parts: Vec::new(),
            read: Vec::new(),
            kept: Vec::new(),
        };
        for part in parts {
            let part = self.part(part, &mut prepared)?;
            prepared.parts.push(part);
        }
        self.number_images(&mut prepared.parts)?;

        Ok(prepared)
    }

    /// Gives each pasted image the next number of the conversation, so the model can name it to `save_image`.
    fn number_images(&self, parts: &mut [Part]) -> Result<(), TurnError> {
        let mut last = self.engine.store.last_image_number(self.session_id)?;
        for part in parts {
            if let Part::File { mime, image, .. } = part
                && mime.starts_with("image/")
            {
                last += 1;
                *image = Some(last);
            }
        }

        Ok(())
    }

    fn part(&self, part: Part, prepared: &mut Prepared) -> Result<Part, TurnError> {
        let Part::File { mime, name, url, .. } = part else {
            return Ok(part);
        };

        if let Some(path) = file_path(&url) {
            if let Some(part) = self.media_file(&mime, &name, &path, &mut prepared.kept) {
                return Ok(part);
            }
            let shown = display_name(self.workspace, &path);
            return Ok(mention_part(&shown, &self.mention(&path, &mut prepared.read)));
        }
        let refuse = |why: String| Err(TurnError::Attachment(format!("{name}: {why}")));
        let Some(data) = DataUrl::parse(&url) else {
            return refuse("only files and data URLs can be attached".into());
        };
        if !data.mime.is_empty() && !data.mime.eq_ignore_ascii_case(&mime) {
            return refuse(format!("it says it is {mime} but its data is {}", data.mime));
        }

        match mime.split('/').next().unwrap_or_default() {
            "text" if data.text().is_some() => Ok(Part::File {
                mime,
                name,
                url,
                path: None,
                image: None,
                media: None,
            }),
            "text" => refuse("its text could not be decoded".into()),
            "image" if !data.base64 || data.bytes().is_none() => refuse("its image data is not valid base64".into()),
            "image" if self.model.attachment => Ok(Part::File {
                mime,
                name,
                url,
                path: None,
                image: None,
                media: None,
            }),
            "image" => Err(TurnError::Attachment(format!(
                "{} cannot read images; pick a model that can, or remove {name}",
                self.model.name
            ))),
            "audio" | "video" => match data.bytes().filter(|_| data.base64) {
                Some(bytes) => self.media_data(&mime, name, bytes, &mut prepared.kept),
                None => refuse("its data is not valid base64".into()),
            },
            _ if mime.eq_ignore_ascii_case(crate::tool::image::PDF) => self.pdf(mime, name, &url, &data),
            _ => refuse(format!(
                "{mime} cannot be sent to a model yet; attach it as text, or as an image the model can read"
            )),
        }
    }

    /// The audio or video file at `path`, which stays where it is; none when it is neither, or may not be read. One the
    /// user attached as such needs no more leave than that; an `@` mention does.
    fn media_file(&self, mime: &str, name: &str, path: &Path, kept: &mut Vec<Vec<u8>>) -> Option<Part> {
        let attached = Kind::of(mime).is_some();
        let allowed = match self.decision(path) {
            Some(Decision::Deny) => false,
            Some(Decision::Ask) => attached,
            Some(Decision::Allow) | None => true,
        };
        if !allowed {
            return None;
        }
        let mut file = std::fs::File::open(path).ok()?;
        let found = probe::probe(&mut file)?;
        let size = file.metadata().ok()?.len();
        let bytes = (size <= MOST_KEPT).then(|| std::fs::read(path).ok()).flatten();
        let media = Media {
            hash: bytes.as_deref().map(crate::store::Store::blob_hash),
            size,
            millis: found.millis,
            refused_by: Vec::new(),
        };
        kept.extend(bytes);

        Some(Part::File {
            mime: found.mime.into(),
            name: name.into(),
            url: file_url(path)?,
            path: (!attached).then(|| display_name(self.workspace, path)),
            image: None,
            media: Some(media),
        })
    }

    /// Audio or video that came as data (from a phone, or another computer), written to a file of the conversation's.
    fn media_data(&self, mime: &str, name: String, bytes: Vec<u8>, kept: &mut Vec<Vec<u8>>) -> Result<Part, TurnError> {
        let found = probe::probe(&mut std::io::Cursor::new(&bytes));
        let kind = mime.split('/').next().unwrap_or_default();
        let hash = crate::store::Store::blob_hash(&bytes);
        let url = place(&self.engine.store, self.session_id, &name, &hash, &bytes).and_then(|path| file_url(&path));
        let Some(url) = url else {
            return Err(TurnError::Attachment(format!(
                "{name}: it could not be written to a file"
            )));
        };
        let media = Media {
            hash: Some(hash),
            size: bytes.len() as u64,
            millis: found.and_then(|found| found.millis),
            refused_by: Vec::new(),
        };
        kept.push(bytes);

        Ok(Part::File {
            mime: found.map_or_else(|| format!("{kind}/x-unrecognized"), |found| found.mime.into()),
            name,
            url,
            path: None,
            image: None,
            media: Some(media),
        })
    }

    /// Whether the rules let `path` be read; none when they need not be asked.
    fn decision(&self, path: &Path) -> Option<Decision> {
        let ask = crate::tool::read_ask(self.workspace, path, "Read")?;
        let permissions = &self.engine.permissions;

        Some(permissions.decide_under(self.session_id, self.policy, self.agent_policy, &ask))
    }

    /// Validates PDF data and model support before admitting the complete PDF.
    fn pdf(&self, mime: String, name: String, url: &str, data: &DataUrl) -> Result<Part, TurnError> {
        let refuse = |why: String| Err(TurnError::Attachment(format!("{name}: {why}")));
        match data.bytes().filter(|_| data.base64) {
            None => refuse("its PDF data is not valid base64".into()),
            Some(bytes) if !bytes.starts_with(b"%PDF-") => refuse("it says it is a PDF but its data is not one".into()),
            Some(_) if !self.model.pdf => Err(TurnError::Attachment(format!(
                "{} cannot read PDFs; pick a model that can, or remove {name}",
                self.model.name
            ))),
            Some(_) => Ok(Part::File {
                mime,
                name,
                url: url.to_string(),
                path: None,
                image: None,
                media: None,
            }),
        }
    }

    /// The mentioned file's text, or a note saying why it was not read.
    fn mention(&self, path: &Path, read_whole: &mut Vec<PathBuf>) -> String {
        let shown = display_name(self.workspace, path);
        match self.decision(path) {
            Some(Decision::Allow) | None => {}
            Some(Decision::Deny) => return format!("[@{shown} was mentioned but a rule forbids reading it.]"),
            Some(Decision::Ask) => {
                return format!(
                    "[@{shown} was mentioned but not read: {}. Use the read tool, which asks the user first.]",
                    why(self.workspace, path)
                );
            }
        }

        match read(path) {
            Ok(Read::Whole(text)) => {
                read_whole.push(path.to_path_buf());
                format!("<file path=\"{shown}\">\n{text}\n</file>")
            }
            // A partial mention is not marked read because the model has not seen the whole file.
            Ok(Read::Partial(text) | Read::Listing(text)) => format!("<file path=\"{shown}\">\n{text}\n</file>"),
            Err(reason) => format!("[@{shown} was mentioned but {reason}.]"),
        }
    }
}

enum Read {
    Whole(String),
    Partial(String),
    Listing(String),
}

/// A `data:` URL taken apart; `mime` is empty when the URL does not say.
struct DataUrl<'a> {
    mime: &'a str,
    base64: bool,
    payload: &'a str,
}

impl<'a> DataUrl<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let (header, payload) = url.strip_prefix("data:")?.split_once(',')?;
        let mut params = header.split(';');
        let mime = params.next().unwrap_or_default().trim();
        let base64 = params.any(|parameter| parameter.trim().eq_ignore_ascii_case("base64"));

        Some(Self { mime, base64, payload })
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        if self.base64 {
            return base64::engine::general_purpose::STANDARD
                .decode(self.payload.trim())
                .ok();
        }

        Some(percent_encoding::percent_decode_str(self.payload).collect())
    }

    fn text(&self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }
}

fn why(workspace: &Path, path: &Path) -> &'static str {
    if crate::tool::sensitive::is_sensitive(path) {
        "it may hold secrets"
    } else if !path.starts_with(workspace) {
        "it is outside the workspace"
    } else {
        "reading it needs approval"
    }
}

/// A file's text within the mention bound, or a directory's entries; `Err` says why neither. Only
/// one byte past the bound is ever read, however large the file.
fn read(path: &Path) -> Result<Read, MentionError> {
    use std::io::Read as _;
    let metadata = std::fs::metadata(path).map_err(|_| MentionError::Missing)?;
    if metadata.is_dir() {
        return Ok(Read::Listing(list(path)));
    }

    let file = std::fs::File::open(path).map_err(MentionError::Read)?;
    let mut bytes = Vec::new();
    file.take(MAX_MENTION_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(MentionError::Read)?;
    let whole = bytes.len() <= MAX_MENTION_BYTES;
    let kept = if whole {
        &bytes[..]
    } else {
        &bytes[..MAX_MENTION_BYTES & !1]
    };
    let text = match decode(kept) {
        Some((text, Encoding::Utf16Le | Encoding::Utf16Be)) => text,
        _ if bytes.iter().take(8000).any(|byte| *byte == 0) => return Err(MentionError::Binary),
        _ => String::from_utf8_lossy(kept).into_owned(),
    };
    if whole {
        return Ok(Read::Whole(text));
    }

    let cut = text.rfind('\n').unwrap_or(0);
    let shown_lines = text[..cut].lines().count();

    Ok(Read::Partial(format!(
        "{}\n\n(cut after {shown_lines} lines; read with offset {} for the rest)",
        &text[..cut],
        shown_lines + 1
    )))
}

fn list(path: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let name = entry.file_name();
            let suffix = if entry.path().is_dir() { "/" } else { "" };

            format!("{}{suffix}", name.to_string_lossy())
        })
        .collect();

    names.sort();
    let total = names.len();
    names.truncate(MAX_LISTED);
    let more = if total > MAX_LISTED {
        format!("\n({} more entries)", total - MAX_LISTED)
    } else {
        String::new()
    };

    format!("{}{more}", names.join("\n"))
}

/// A mention as the model reads it, a text file, that remembers which workspace file it was.
fn mention_part(shown: &str, text: &str) -> Part {
    let url = format!(
        "data:text/plain;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(text)
    );

    Part::File {
        mime: "text/plain".into(),
        name: shown.into(),
        url,
        path: Some(shown.into()),
        image: None,
        media: None,
    }
}

fn display_name(workspace: &Path, path: &Path) -> String {
    crate::tool::display(path, workspace)
}

/// Writes an attached file's bytes into the conversation's scratch folder, where the model may work on it unasked.
pub(super) fn place(
    store: &crate::store::Store,
    session_id: &str,
    name: &str,
    hash: &str,
    bytes: &[u8],
) -> Option<PathBuf> {
    let name: String = name
        .chars()
        .map(|char| {
            if char.is_alphanumeric() || matches!(char, '.' | '-' | '_') {
                char
            } else {
                '_'
            }
        })
        .collect();
    // The end is kept, for its extension.
    let skipped = name.chars().count().saturating_sub(80);
    let name: String = name.chars().skip(skipped).collect();
    let path = crate::tool::conversation_scratch(store, session_id).join(format!("{}-{name}", &hash[..8]));
    if std::fs::metadata(&path).is_ok_and(|there| there.len() == bytes.len() as u64) {
        return Some(path);
    }

    std::fs::write(&path, bytes).ok().map(|()| path)
}

fn file_url(path: &Path) -> Option<String> {
    reqwest::Url::from_file_path(path).ok().map(String::from)
}

/// Where an attached file is, by its part's `url`.
pub(super) fn media_path(url: &str) -> Option<PathBuf> {
    reqwest::Url::parse(url).ok()?.to_file_path().ok()
}

/// The resolved path of a `file:` URL, as the UI sends for an @ mention.
fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let decoded = percent_encoding::percent_decode_str(rest).decode_utf8().ok()?;
    let windows_drive = decoded.len() > 2 && decoded.starts_with('/') && decoded.as_bytes()[2] == b':';
    let raw = if windows_drive { &decoded[1..] } else { &decoded[..] };

    Some(crate::tool::canonical(Path::new(raw)))
}

/// A text data URL's content, for the request builder. Admission already refused any that fail here.
pub(crate) fn data_text(url: &str) -> Option<String> {
    DataUrl::parse(url)?.text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_resolve_on_both_platforms_and_data_urls_decode() {
        let windows = file_path("file:///C:/repo/my%20notes.md").unwrap();
        assert!(
            windows
                .to_string_lossy()
                .replace('\\', "/")
                .ends_with("repo/my notes.md"),
            "{windows:?}"
        );
        assert!(file_path("https://example.com/a").is_none());
        assert_eq!(data_text("data:text/plain;base64,aGVsbG8="), Some("hello".into()));
        assert_eq!(
            data_text("data:text/plain;charset=utf-8;base64,aGVsbG8="),
            Some("hello".into())
        );
        assert_eq!(data_text("data:text/plain,a%20b"), Some("a b".into()));
        assert_eq!(data_text("data:text/plain;base64,not base64!"), None);
        assert_eq!(data_text("data:text/plain;base64,/w=="), None, "not UTF-8");
    }

    #[test]
    fn a_large_file_is_read_only_up_to_the_bound() {
        let dir = crate::platform::temp::test_run().join(format!("drift-mention-{}", crate::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.txt");
        std::fs::write(&big, "line\n".repeat(MAX_MENTION_BYTES)).unwrap();

        let Ok(Read::Partial(text)) = read(&big) else {
            panic!("a file past the bound is partial")
        };
        assert!(text.len() < MAX_MENTION_BYTES + 200 && text.ends_with("for the rest)"));

        std::fs::write(&big, "small\n").unwrap();

        assert!(matches!(read(&big), Ok(Read::Whole(text)) if text == "small\n"));
        std::fs::remove_dir_all(dir).ok();
    }
}
