//! What a link in a reply points at: a web page, a file on this computer (at a line when it names one), or nothing
//! Drift opens.

/// A link as Drift opens it.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// A web address, opened in the user's browser.
    External(String),
    /// A file, absolute or relative to the workspace, as written with `/` or `\`.
    File { path: String, line: Option<u32> },
    /// A fragment of the page, a query, an unknown scheme or anything malformed.
    Ignored,
}

fn drive_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\')
}

/// `path` starts at a drive, a share or the root, as the engine's computer writes it, which need not be this one.
pub fn whole(path: &str) -> bool {
    drive_absolute(path) || path.starts_with(['/', '\\'])
}

/// The folder a file is in, as its path is written.
pub fn folder(path: &str) -> &str {
    path.rfind(['/', '\\']).map_or("", |end| &path[..=end])
}

/// The last part of a path, or all of one that has no parts.
pub fn name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && !part.ends_with(':'))
        .unwrap_or(path)
}

/// A scheme such as `https:` or `vscode:`, which a drive letter is not.
fn has_scheme(link: &str) -> bool {
    let Some((scheme, _)) = link.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "+.-".contains(letter))
}

/// `%XX` escapes decoded; `None` when one is malformed, decodes to a control character, or is not UTF-8.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        if byte != b'%' {
            bytes.push(byte);
            rest = tail;
            continue;
        }
        let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
        bytes.push(u8::from_str_radix(hex, 16).ok()?);
        rest = &tail[2..];
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.chars().any(char::is_control))
}

/// The line `#L12`, `#L12C3` or `#L12-L20` names.
fn fragment_line(fragment: &str) -> Option<u32> {
    let rest = fragment.strip_prefix('L')?;
    let end = rest.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(rest.len());
    let tail = &rest[end..];
    let well_formed = tail.is_empty()
        || tail
            .strip_prefix('C')
            .is_some_and(|column| column.parse::<u32>().is_ok())
        || tail.strip_prefix("-L").is_some_and(|last| last.parse::<u32>().is_ok());
    rest[..end].parse().ok().filter(|line| *line > 0 && well_formed)
}

/// `path.ext:12` or `path.ext:12:3`, as models cite code, split into the path and its line.
fn citation(target: &str) -> Option<(&str, u32)> {
    let (head, last) = target.rsplit_once(':')?;
    let last: u32 = last.parse().ok()?;
    let (path, line) = match head.rsplit_once(':') {
        Some((path, line)) if line.parse::<u32>().is_ok() && !path.is_empty() => (path, line.parse().ok()?),
        _ => (head, last),
    };
    let named = path.rsplit(['/', '\\']).next().unwrap_or(path);
    (line > 0 && named.contains('.')).then_some((path, line))
}

fn file(target: &str, fragment: Option<&str>) -> Link {
    if target.is_empty() || target.contains('?') || target.to_ascii_lowercase().contains("%2f") {
        return Link::Ignored;
    }
    let (target, cited) = match citation(target) {
        Some((path, line)) if fragment.is_none() => (path, Some(line)),
        _ => (target, None),
    };
    let Some(path) = decoded(target) else {
        return Link::Ignored;
    };
    let path = match path.strip_prefix('/') {
        Some(rest) if drive_absolute(rest) => rest.to_string(),
        _ => path,
    };
    let line = cited.or_else(|| fragment.and_then(fragment_line));
    Link::File { path, line }
}

/// The one of `files` a reply means by `cited`, the end of its path or all of it; none when several end so.
pub fn meant<'a>(cited: &str, files: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let key = |path: &str| path.replace('\\', "/").to_lowercase();
    let cited = key(cited);
    let cited = cited.trim_start_matches("./");
    let mut found: Option<&str> = None;
    for file in files {
        let whole = key(file);
        let fits = whole
            .strip_suffix(cited)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
        match found {
            _ if !fits => {}
            Some(other) if key(other) != whole => return None,
            _ => found = Some(file),
        }
    }
    found
}

/// What `raw`, a link's address as the reply wrote it, opens.
pub fn classify(raw: &str) -> Link {
    if raw.is_empty() || raw.trim() != raw || raw.chars().any(char::is_control) {
        return Link::Ignored;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        return match raw.contains('\\') {
            true => Link::Ignored,
            false => Link::External(raw.to_string()),
        };
    }
    if raw.starts_with('#') {
        return Link::Ignored;
    }
    let (target, fragment) = match raw.split_once('#') {
        Some((target, fragment)) => (target, Some(fragment)),
        None => (raw, None),
    };
    if lower.starts_with("file://") {
        let path = &target["file://".len()..];
        return match path.strip_prefix("localhost").unwrap_or(path) {
            rest if rest.starts_with('/') => file(rest, fragment),
            _ => Link::Ignored,
        };
    }
    if !drive_absolute(raw) && has_scheme(target) {
        return Link::Ignored;
    }
    // A lone leading backslash is relative to the drive, which no reply means.
    if target.starts_with('\\') && !target.starts_with("\\\\") {
        return Link::Ignored;
    }
    file(target, fragment)
}

#[cfg(test)]
mod tests {
    use super::{Link, classify, folder, meant, name, whole};

    #[test]
    fn a_path_is_read_as_the_computer_it_is_on_writes_it() {
        assert!(whole(r"C:\code\a.rs") && whole("/home/a.rs") && !whole("src/a.rs"));
        assert_eq!(
            (name(r"C:\code\drift\"), name("/home/kyle"), name("C:\\")),
            ("drift", "kyle", "C:\\")
        );
        assert_eq!((folder(r"C:\code\a.md"), folder("a.md")), ("C:\\code\\", ""));
    }

    #[test]
    fn a_short_citation_means_the_one_file_that_ends_so() {
        let files = [
            "C:\\a\\src\\ui\\app.rs",
            "C:/a/src/engine/mod.rs",
            "c:/A/src/ui/App.rs",
            "C:/a/src/ui/mod.rs",
        ];
        assert_eq!(meant("app.rs", files), Some(files[2]));
        assert_eq!(meant("engine/mod.rs", files), Some(files[1]));
        assert_eq!(meant("mod.rs", files), None);
        assert_eq!(meant("pp.rs", files), None);
    }

    fn file(path: &str, line: Option<u32>) -> Link {
        Link::File {
            path: path.into(),
            line,
        }
    }

    #[test]
    fn web_addresses_open_in_the_browser_and_others_are_left() {
        assert_eq!(
            classify("https://example.com/a?b#c"),
            Link::External("https://example.com/a?b#c".into())
        );
        assert_eq!(classify("#heading"), Link::Ignored);
        assert_eq!(classify("vscode://file/a"), Link::Ignored);
        assert_eq!(classify("src/a.rs?x=1"), Link::Ignored);
        assert_eq!(classify(" src/a.rs"), Link::Ignored);
    }

    #[test]
    fn files_keep_the_line_they_name() {
        assert_eq!(classify("src/main.rs"), file("src/main.rs", None));
        assert_eq!(classify("src/main.rs#L12"), file("src/main.rs", Some(12)));
        assert_eq!(classify("src/main.rs#L12C4"), file("src/main.rs", Some(12)));
        assert_eq!(classify("src/main.rs#L12-L20"), file("src/main.rs", Some(12)));
        assert_eq!(classify("src/main.rs:40"), file("src/main.rs", Some(40)));
        assert_eq!(classify("src/main.rs:40:2"), file("src/main.rs", Some(40)));
        assert_eq!(classify("my%20notes.md"), file("my notes.md", None));
    }

    #[test]
    fn absolute_paths_and_file_addresses_are_files() {
        assert_eq!(classify("C:/work/a.md"), file("C:/work/a.md", None));
        assert_eq!(classify("C:\\work\\a.md:3"), file("C:\\work\\a.md", Some(3)));
        assert_eq!(classify("file:///C:/work/a.md"), file("C:/work/a.md", None));
        assert_eq!(classify("file:///home/a.md#L2"), file("/home/a.md", Some(2)));
        assert_eq!(classify("\\a.md"), Link::Ignored);
    }
}
