//! What an `exec` or `wait` call returns to the model: Codex's status header, then the output, cut to its budget.

use std::time::Duration;

/// The output budget when the call names none, in tokens.
pub(crate) const DEFAULT_MAX_TOKENS: usize = 10_000;
const BYTES_PER_TOKEN: usize = 4;

/// The state a failed script's call is marked with.
pub(crate) const FAILED: &str = "failed";

/// How a cell stood when its call returned.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    Completed,
    Failed(String),
    Terminated,
    Running(String),
}

impl Status {
    /// The status as the part's metadata names it for the UI.
    pub(crate) fn state(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed(_) => FAILED,
            Self::Terminated => "terminated",
            Self::Running(_) => "running",
        }
    }

    pub(crate) fn header(&self) -> String {
        match self {
            Self::Completed => "Script completed".into(),
            Self::Failed(_) => "Script failed".into(),
            Self::Terminated => "Script terminated".into(),
            Self::Running(cell) => format!("Script running with cell ID {cell}"),
        }
    }
}

/// The result text: the header, then each text item on its own line, then a failure's error, within `max_tokens`.
pub(crate) fn result(status: &Status, wall: Duration, texts: &[String], max_tokens: usize) -> String {
    let mut items = texts.to_vec();
    if let Status::Failed(error) = status {
        items.push(format!("Script error:\n{error}"));
    }
    let body = truncate(&items.join("\n"), max_tokens);

    format!(
        "{}\nWall time {:.1} seconds\nOutput:\n{body}",
        status.header(),
        wall.as_secs_f64()
    )
}

/// The start and end of `text` within `max_tokens`, marked as Codex marks a cut.
fn truncate(text: &str, max_tokens: usize) -> String {
    let max_bytes = max_tokens.saturating_mul(BYTES_PER_TOKEN);
    if text.len() <= max_bytes {
        return text.into();
    }
    let head = text.floor_char_boundary(max_bytes / 2);
    let tail = text.ceil_char_boundary(text.len() - (max_bytes - max_bytes / 2));
    let removed = (text.len() - max_bytes).div_ceil(BYTES_PER_TOKEN);

    format!(
        "Warning: truncated output (original token count: {})\nTotal output lines: {}\n\n{}…{removed} tokens truncated…{}",
        text.len().div_ceil(BYTES_PER_TOKEN),
        text.lines().count(),
        &text[..head],
        &text[tail..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_read_as_codex_writes_them() {
        let wall = Duration::from_millis(120);
        assert_eq!(
            result(&Status::Completed, wall, &["a".into(), "b".into()], 100),
            "Script completed\nWall time 0.1 seconds\nOutput:\na\nb"
        );
        assert_eq!(
            result(&Status::Failed("Error: boom".into()), wall, &[], 100),
            "Script failed\nWall time 0.1 seconds\nOutput:\nScript error:\nError: boom"
        );
        assert_eq!(
            result(&Status::Running("3".into()), wall, &[], 100),
            "Script running with cell ID 3\nWall time 0.1 seconds\nOutput:\n"
        );
    }

    #[test]
    fn long_output_keeps_its_ends_as_codex_cuts_it() {
        let text = "0123456789012345678901234567890123456789";

        assert_eq!(
            truncate(text, 5),
            "Warning: truncated output (original token count: 10)\nTotal output lines: 1\n\n\
             0123456789…5 tokens truncated…0123456789"
        );
        assert_eq!(truncate("short", 5), "short");
    }
}
