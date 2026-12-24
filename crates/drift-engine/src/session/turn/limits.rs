use super::*;

/// Words that mark a shell command as waiting on purpose, the way polling does.
const WAITS: [&str; 5] = ["sleep", "start-sleep", "timeout", "wait", "watch"];
/// Tools whose images are files or pages that stay the same however long they are watched.
const STILL_IMAGES: [&str; 2] = ["read", "webfetch"];

impl WrapUp {
    pub(super) fn instruction(self) -> String {
        let why = match self {
            Self::Repeated(times) => format!("Your last {times} steps made the same calls and got the same results"),
            Self::OutOfTurns => "This is the last turn you were given".to_string(),
        };

        format!(
            "<system-reminder>\n{why}, so tools \
             are off for this reply. Answer with text only, no tool calls: say that the turn stops here, \
             summarise what you found and did, list what is still undone, and say what should happen \
             next.\n</system-reminder>"
        )
    }

    pub(super) fn pause_reason(self) -> String {
        let why = match self {
            Self::Repeated(times) => format!("the last {times} steps made the same calls and got the same results"),
            Self::OutOfTurns => "it took every turn it was given".to_string(),
        };

        format!("Paused: {why}. Send a message to carry on or change course.")
    }
}

impl Repeats {
    /// `Some(times)` once the same step has come back as many times in a row as the limit allows.
    pub(super) fn record(&mut self, calls: Vec<CallTrace>, limits: &crate::config::Limits) -> Option<u32> {
        if calls.is_empty() {
            *self = Self::default();
            return None;
        }

        if calls == self.last {
            self.count += 1;
        } else {
            self.last = calls;
            self.count = 1;
        }
        let limit = if self.last.iter().any(waits) {
            limits.polls
        } else {
            limits.repeats
        };

        (self.count >= limit).then_some(self.count)
    }
}

/// Waits on purpose: a shell sleep, a tool asked to wait, or a screenshot of something still loading.
pub(super) fn waits(call: &CallTrace) -> bool {
    if !call.images.is_empty() && !STILL_IMAGES.contains(&call.name.as_str()) {
        return true;
    }
    let Ok(input) = serde_json::from_str::<serde_json::Value>(&call.input) else {
        return false;
    };
    if input["action"] == "wait" || input["wait_seconds"].as_u64().is_some_and(|seconds| seconds > 0) {
        return true;
    }

    let command = input["command"].as_str().unwrap_or_default().to_ascii_lowercase();
    let mut words = command.split(|character: char| !character.is_ascii_alphanumeric() && character != '-');

    call.name == "bash" && words.any(|word| WAITS.contains(&word))
}
