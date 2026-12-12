//! What an Antigravity request says of its conversation beyond the messages it carries, and how it shows the
//! history a compaction replaced.

/// The conversation's past as Antigravity counts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Steps, replies and prompts before the latest compaction, its own checkpoint step counted: Antigravity numbers
    /// a conversation's steps from its start, compactions and all.
    pub steps: usize,
    pub replies: usize,
    pub prompts: usize,
    /// Claude, or any model but Gemini, wrote part of the conversation.
    pub claude: bool,
    pub other_model: bool,
}

/// The opening of a compacted conversation's first turn, as Antigravity 2.40 writes it: the prompts the summary
/// covers, the summary itself, and where its transcript logs would be.
pub(crate) fn context_summary(summary: &str, generated_ms: i64, requests: &[String]) -> String {
    // The model wraps its summary in the tags Antigravity asked for; Antigravity keeps what is inside.
    let summary = summary.trim();
    let summary = summary
        .strip_prefix("<summary>")
        .and_then(|inner| inner.strip_suffix("</summary>"))
        .map_or(summary, str::trim);
    let at = time::OffsetDateTime::from_unix_timestamp(generated_ms / 1000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let at = at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let listed = requests
        .iter()
        .enumerate()
        .fold(String::new(), |listed, (index, request)| {
            listed
                + &format!(
                    "{}. {request}
",
                    index + 1
                )
        });

    format!(
        "{OPEN}\nThe following is a summary of the conversation history that has been truncated to fit within the context window:\n\nThis summary was generated at {at}.\n\n# User Requests\nThe following were the most recent user requests in chronological order:\n{listed}\n# Previous Session Summary:\n<summary>\n{summary}\n</summary>\n\n# Conversation Logs\nStart with the compact transcript; if a step has `truncated_fields`, read only that specific line in `transcript_full.jsonl`:\n- `<appDataDir>/brain/<conversation-id>/.system_generated/logs/transcript.jsonl`\n- `<appDataDir>/brain/<conversation-id>/.system_generated/logs/transcript_full.jsonl`\n</CONTEXT_SUMMARY>"
    )
}

pub(crate) const OPEN: &str = "<CONTEXT_SUMMARY>";
pub(crate) const MODEL_NOTE: &str = "<USER_SETTINGS_CHANGE>";

/// The note on a prompt whose model changed, as Antigravity 2.40 writes it; `from` is `None` on a conversation's first.
pub(crate) fn model_note(from: &str, to: &str) -> String {
    format!(
        "{MODEL_NOTE}\nThe user changed setting `Model Selection` from {from} to {to}. No need to comment on this change if the user doesn't ask about it. If reporting what model you are, please use a human readable name instead of the exact string.\n</USER_SETTINGS_CHANGE>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compacted_conversation_opens_with_antigravity_s_context_summary_as_captured() {
        let requests = ["Read b.txt.".to_string(), "/compact ".to_string()];

        let written = context_summary("1. **Task Overview**\n   - done", 1_797_091_558_000, &requests);
        assert_eq!(
            written,
            "<CONTEXT_SUMMARY>\nThe following is a summary of the conversation history that has been truncated to fit within the context window:\n\nThis summary was generated at 2026-12-12T16:05:58Z.\n\n# User Requests\nThe following were the most recent user requests in chronological order:\n1. Read b.txt.\n2. /compact \n\n# Previous Session Summary:\n<summary>\n1. **Task Overview**\n   - done\n</summary>\n\n# Conversation Logs\nStart with the compact transcript; if a step has `truncated_fields`, read only that specific line in `transcript_full.jsonl`:\n- `<appDataDir>/brain/<conversation-id>/.system_generated/logs/transcript.jsonl`\n- `<appDataDir>/brain/<conversation-id>/.system_generated/logs/transcript_full.jsonl`\n</CONTEXT_SUMMARY>"
        );
    }
}
