use super::command;
pub use drift_types::permission::{Ask, MAX_ASK_DIFF, Reason};

/// A shell ask as the dialect reads `line`.
pub fn shell_ask(dialect: command::Dialect, line: &str, title: impl Into<String>) -> Ask {
    let mut ask = Ask::new("bash", line, title);
    if let Some(split) = command::split(dialect, line) {
        ask.commands = Some(split.commands);
        ask.canonical = split.canonical;
        ask.writes = split.writes;
    }

    ask
}

/// Keeps only the commands `keep` says, their canonical forms with them.
pub(super) fn retain_commands(ask: &mut Ask, mut keep: impl FnMut(&str) -> bool) {
    let Some(commands) = ask.commands.take() else { return };
    let canonical = std::mem::take(&mut ask.canonical);
    let pairs: Vec<(String, String)> = commands
        .into_iter()
        .zip(canonical.into_iter().chain(std::iter::repeat(String::new())))
        .filter(|(command, _)| keep(command))
        .collect();

    ask.canonical = pairs.iter().map(|(_, canonical)| canonical.clone()).collect();
    ask.commands = Some(pairs.into_iter().map(|(command, _)| command).collect());
}
