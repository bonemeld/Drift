//! How a turn's parts fold into rows: looking (reads, searches, listings) into one "explored" row, runs of
//! calls of a kind the user groups into one "ran" row, across the steps of a turn. What the model was told between its
//! calls and what it thought fold into either, where the user groups that.

use drift_types::session::{MessageWithParts, Part, PartRow, Role, ToolStatus};

use super::note;
use crate::tools::{Call, Kind};

/// Where a part sits: its message's place in the transcript and its own place in that message.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct At {
    pub message: usize,
    pub part: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Group {
    /// Consecutive calls that only look.
    Explored(Vec<At>),
    /// Two or more consecutive calls, notes or thoughts of kinds that group.
    Run(Vec<At>),
    Part(At),
}

impl Group {
    pub fn members(&self) -> &[At] {
        match self {
            Self::Explored(members) | Self::Run(members) => members,
            Self::Part(at) => std::slice::from_ref(at),
        }
    }

    /// Takes `fresh` in, when the two fold into one row: calls with their like, and anything else with either.
    fn take(&mut self, fresh: &Self, messages: &[MessageWithParts]) -> bool {
        let callless = |group: &Self| {
            let mut parts = group
                .members()
                .iter()
                .map(|at| &messages[at.message].parts[at.part].part);
            parts.all(|part| !matches!(part, Part::ToolCall { .. }))
        };
        let looks = match (&*self, fresh) {
            (Self::Part(_), _) | (_, Self::Part(_)) => return false,
            (Self::Explored(_), Self::Explored(_)) => true,
            (Self::Run(_), Self::Run(_)) => false,
            (Self::Explored(_), Self::Run(_)) if callless(fresh) => true,
            (Self::Run(_), Self::Explored(_)) if callless(self) => true,
            _ => return false,
        };
        let mut members = self.members().to_vec();
        members.extend_from_slice(fresh.members());
        *self = if looks {
            Self::Explored(members)
        } else {
            Self::Run(members)
        };
        true
    }
}

/// What folds: shown reasoning, and the kinds of consecutive rows that fold into one.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    pub reasoning: bool,
    pub kinds: Vec<Kind>,
}

impl Fold {
    /// Reasoning as given, and every kind but edits grouped, so each change is seen.
    pub fn new(reasoning: bool) -> Self {
        Self {
            reasoning,
            kinds: vec![Kind::Commands, Kind::Fetches, Kind::Mcp, Kind::Other],
        }
    }
}

/// Whether a part draws anything in a reply; reasoning only when the user asked to see it.
pub fn part_visible(part: &Part, reasoning: bool) -> bool {
    match part {
        Part::Text { text } => !text.trim().is_empty(),
        Part::Reasoning { text, .. } => reasoning && !text.trim().is_empty(),
        Part::ToolCall { .. } => Call::of(part).is_some_and(|call| !call.hidden()),
        Part::Compaction { .. } | Part::File { .. } | Part::Context { .. } | Part::InstructionUpdate { .. } => true,
        _ => false,
    }
}

/// A reply that starts or ends a flow: nothing merges across a summary, a failure or a compaction.
fn boundary(message: &MessageWithParts) -> bool {
    message.info.summary
        || super::message::problem(&message.info).is_some()
        || message
            .parts
            .iter()
            .any(|row| matches!(row.part, Part::Compaction { .. }))
}

fn assistant(message: &MessageWithParts) -> bool {
    message.info.role == Role::Assistant
}

/// A reply, or a message holding only what the engine told the model: the turn goes on through it.
pub(super) fn goes_on(message: &MessageWithParts) -> bool {
    let told = || !message.parts.is_empty() && message.parts.iter().all(|row| note::rides(&row.part));
    assistant(message) || told()
}

/// The grouping setting that covers a part's row.
pub(super) fn kind(part: &Part) -> Option<Kind> {
    match part {
        Part::Reasoning { .. } => Some(Kind::Thinking),
        part => Call::of(part).map_or_else(|| note::kind(part), |call| call.kind()),
    }
}

/// A completed script folds under its first ordinary action, never under a special card or an invisible todo.
pub(super) fn script_action<'a>(message: &'a MessageWithParts, part: &Part) -> Option<&'a PartRow> {
    let Part::ToolCall {
        call_id,
        name,
        status: ToolStatus::Done,
        metadata: Some(meta),
        ..
    } = part
    else {
        return None;
    };
    if name != "exec" || meta.state.as_deref() != Some("completed") {
        return None;
    }
    message.parts.iter().find(|row| {
        Call::of(&row.part).is_some_and(|call| {
            call.meta.and_then(|meta| meta.cell.as_ref()) == Some(call_id)
                && (call.explores() || call.kind().is_some_and(|kind| kind != Kind::Agents))
        })
    })
}

pub(super) fn folded_script(message: &MessageWithParts, part: usize) -> Option<usize> {
    let row = message.parts.get(part)?;
    let parent = Call::of(&row.part)?.meta?.cell.as_ref()?;
    message.parts.iter().position(|script| {
        matches!(&script.part, Part::ToolCall { call_id, .. } if call_id == parent)
            && script_action(message, &script.part).is_some_and(|action| action.id == row.id)
    })
}

/// One message's rows, each on its own: a reply's parts, or what rides along on a prompt.
fn own(index: usize, message: &MessageWithParts, fold: &Fold) -> Vec<Group> {
    let shows = |row: &PartRow| match message.info.role {
        Role::User => note::kind(&row.part).is_some(),
        Role::Assistant => part_visible(&row.part, fold.reasoning) && script_action(message, &row.part).is_none(),
    };
    let parts = message.parts.iter().enumerate().filter(|(_, row)| shows(row));
    let single = |(part, row): (usize, &PartRow)| {
        let at = At { message: index, part };
        match kind(&row.part) {
            _ if Call::of(&row.part).is_some_and(|call| call.explores()) => Group::Explored(vec![at]),
            Some(kind) if fold.kinds.contains(&kind) => Group::Run(vec![at]),
            _ => Group::Part(at),
        }
    };
    parts.map(single).collect()
}

/// A run of one goes back to being a plain row.
fn settled(groups: Vec<Group>) -> Vec<Group> {
    groups
        .into_iter()
        .map(|group| match group {
            Group::Run(members) if members.len() == 1 => Group::Part(members[0]),
            other => other,
        })
        .collect()
}

/// The groups each message draws, for `messages[from..to]`: a reply whose calls all joined the group above
/// draws none of its own. What does not group is a row of its own, between the calls it came between.
pub fn group(messages: &[MessageWithParts], from: usize, to: usize, fold: &Fold) -> Vec<Vec<Group>> {
    let mut result: Vec<Vec<Group>> = Vec::with_capacity(to - from);
    // The group a following reply's first calls may join, as (message, group) within `result`.
    let mut trailing: Option<(usize, usize)> = None;
    let mut open = false;

    for (index, message) in messages.iter().enumerate().take(to).skip(from) {
        // A prompt ends the flow, after what rides along on it.
        let ends = !goes_on(message) || (assistant(message) && boundary(message));
        if !open || (ends && assistant(message)) {
            trailing = None;
        }
        let mut groups: Vec<Group> = Vec::new();
        for fresh in own(index, message, fold) {
            let last = trailing.and_then(|(message, group)| match message == result.len() {
                true => groups.get_mut(group),
                false => result[message].get_mut(group),
            });
            if last.is_some_and(|last| last.take(&fresh, messages)) {
                continue;
            }
            let folds = !matches!(fresh, Group::Part(_));
            trailing = folds.then_some((result.len(), groups.len()));
            groups.push(fresh);
        }
        result.push(groups);
        open = !ends;
    }

    // A run is only complete once every step that continues it has been read.
    result.into_iter().map(settled).collect()
}

/// The turn's messages around `index`, whose groups can change when it does, and the prompt after them, whose notes
/// can join theirs.
pub fn flow_around(messages: &[MessageWithParts], index: usize) -> (usize, usize) {
    let mut from = index;
    while from > 0 && goes_on(&messages[from - 1]) {
        from -= 1;
    }
    let mut to = (index + 1).min(messages.len());
    while to < messages.len() && (to == index + 1 || goes_on(&messages[to - 1])) {
        to += 1;
    }
    (from, to)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn message(id: &str, role: &str, status: &str, parts: Vec<Value>) -> MessageWithParts {
        let parts: Vec<Value> = parts
            .into_iter()
            .enumerate()
            .map(|(index, mut part)| {
                let row = json!({ "id": format!("{id}-{index}"), "messageId": id, "sessionId": "s" });
                part.as_object_mut().unwrap().extend(row.as_object().unwrap().clone());
                part
            })
            .collect();
        serde_json::from_value(json!({
            "id": id, "sessionId": "s", "role": role, "status": status, "cost": 0.0, "createdAt": 0,
            "usage": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "parts": parts,
        }))
        .unwrap()
    }

    fn reply(id: &str, parts: Vec<Value>) -> MessageWithParts {
        message(id, "assistant", "done", parts)
    }

    fn call(name: &str) -> Value {
        json!({ "type": "tool_call", "callId": name, "name": name, "input": {}, "status": "done" })
    }

    fn text(words: &str) -> Value {
        json!({ "type": "text", "text": words })
    }

    fn at(message: usize, part: usize) -> At {
        At { message, part }
    }

    #[test]
    fn looking_folds_into_one_row_across_the_steps_of_a_turn() {
        let messages = vec![
            message("u", "user", "done", vec![text("go")]),
            reply("a", vec![text("Looking."), call("read"), call("grep")]),
            reply("b", vec![call("read")]),
            reply("c", vec![text("Found it.")]),
        ];
        let groups = group(&messages, 0, messages.len(), &Fold::new(false));

        assert_eq!(
            groups[1],
            [
                Group::Part(at(1, 0)),
                Group::Explored(vec![at(1, 1), at(1, 2), at(2, 0)])
            ]
        );
        assert!(
            groups[2].is_empty(),
            "a step whose calls joined the group above draws nothing"
        );
        assert_eq!(groups[3], [Group::Part(at(3, 0))]);
    }

    #[test]
    fn script_actions_group_across_steps_and_keep_the_source_under_just_one_action() {
        let nested = |name: &str| {
            let mut row = call(name);
            row["metadata"] = json!({ "cell": "exec" });
            row
        };
        let mut script = call("exec");
        script["metadata"] = json!({ "state": "completed" });
        let messages = [
            reply(
                "a",
                vec![script.clone(), nested("todowrite"), nested("bash"), nested("bash")],
            ),
            reply("b", vec![script.clone(), nested("bash")]),
            reply("c", vec![script, nested("read")]),
        ];
        let groups = group(&messages, 0, messages.len(), &Fold::new(false));
        assert_eq!(groups[0], [Group::Run(vec![at(0, 2), at(0, 3), at(1, 1)])]);
        assert!(groups[1].is_empty());
        assert_eq!(groups[2], [Group::Explored(vec![at(2, 1)])]);
        assert_eq!(folded_script(&messages[0], 2), Some(0));
        assert_eq!(folded_script(&messages[0], 3), None);
    }

    #[test]
    fn standalone_failed_and_yielded_scripts_keep_their_own_rows() {
        for state in ["completed", "failed", "running"] {
            let mut script = call("exec");
            script["metadata"] = json!({ "state": state });
            let mut other = call("bash");
            if state != "completed" {
                other["metadata"] = json!({ "cell": "exec" });
            }
            let messages = [reply("a", vec![script, other])];
            assert_eq!(
                group(&messages, 0, 1, &Fold::new(false))[0],
                [Group::Run(vec![at(0, 0), at(0, 1)])]
            );
        }
    }

    #[test]
    fn commands_run_together_until_text_comes_between() {
        let messages = vec![reply(
            "a",
            vec![call("bash"), call("webfetch"), text("Now"), call("bash")],
        )];
        let groups = group(&messages, 0, 1, &Fold::new(false));

        assert_eq!(
            groups[0],
            [
                Group::Run(vec![at(0, 0), at(0, 1)]),
                Group::Part(at(0, 2)),
                Group::Part(at(0, 3))
            ]
        );
    }

    #[test]
    fn edits_and_todos_never_group() {
        let messages = vec![reply("a", vec![call("edit"), call("todowrite"), call("edit")])];

        assert_eq!(
            group(&messages, 0, 1, &Fold::new(false))[0],
            [Group::Part(at(0, 0)), Group::Part(at(0, 2))]
        );
    }

    #[test]
    fn shown_reasoning_is_its_own_row_between_the_calls_it_came_between() {
        let thought = json!({ "type": "reasoning", "text": "Which file holds it?" });
        let messages = vec![reply("a", vec![call("read"), thought, call("grep")])];

        assert_eq!(
            group(&messages, 0, 1, &Fold::new(false))[0],
            [Group::Explored(vec![at(0, 0), at(0, 2)])]
        );
        assert_eq!(
            group(&messages, 0, 1, &Fold::new(true))[0],
            [
                Group::Explored(vec![at(0, 0)]),
                Group::Part(at(0, 1)),
                Group::Explored(vec![at(0, 2)])
            ]
        );
    }

    #[test]
    fn a_failed_step_starts_a_new_flow() {
        let messages = vec![
            reply("a", vec![call("read")]),
            message("b", "assistant", "error", vec![call("read")]),
        ];
        let groups = group(&messages, 0, 2, &Fold::new(false));

        assert_eq!(groups[0], [Group::Explored(vec![at(0, 0)])]);
        assert_eq!(groups[1], [Group::Explored(vec![at(1, 0)])]);
    }

    #[test]
    fn a_flow_is_the_run_of_replies_around_a_message() {
        let messages = vec![
            message("u", "user", "done", vec![]),
            reply("a", vec![]),
            reply("b", vec![]),
            message("v", "user", "done", vec![]),
        ];

        assert_eq!(flow_around(&messages, 2), (1, 4));
        assert_eq!(flow_around(&messages, 0), (0, 4));
    }

    fn told(id: &str, outcome: &str) -> MessageWithParts {
        let note = json!({ "type": "task_result", "taskId": "t", "workerSessionId": "w", "description": "Look",
            "outcome": outcome, "text": "Found it" });
        message(id, "user", "done", vec![note])
    }

    fn kinds(kinds: &[Kind]) -> Fold {
        Fold {
            reasoning: false,
            kinds: kinds.to_vec(),
        }
    }

    #[test]
    fn what_a_subagent_writes_joins_the_calls_around_it_while_its_end_stays_seen() {
        let messages = vec![
            reply("a", vec![call("bash")]),
            told("b", "message"),
            reply("c", vec![call("bash")]),
            told("d", "replied"),
            reply("e", vec![call("bash")]),
        ];
        let groups = group(&messages, 0, 5, &kinds(&[Kind::Commands, Kind::Messages]));

        assert_eq!(groups[0], [Group::Run(vec![at(0, 0), at(1, 0), at(2, 0)])]);
        assert!(groups[1].is_empty() && groups[2].is_empty());
        assert_eq!(groups[3], [Group::Part(at(3, 0))]);
        assert_eq!(groups[4], [Group::Part(at(4, 0))]);
        let apart = group(&messages, 0, 5, &kinds(&[Kind::Commands]));
        assert_eq!(apart[1], [Group::Part(at(1, 0))], "ungrouped, it stands between them");
    }

    #[test]
    fn a_message_folds_in_with_looking_too() {
        let messages = vec![
            told("a", "message"),
            reply("b", vec![call("read")]),
            told("c", "message"),
            reply("d", vec![call("grep")]),
        ];
        let groups = group(&messages, 0, 4, &kinds(&[Kind::Messages]));

        assert_eq!(
            groups[0],
            [Group::Explored(vec![at(0, 0), at(1, 0), at(2, 0), at(3, 0)])]
        );
    }

    #[test]
    fn a_prompt_ends_the_run_after_the_notes_it_carries() {
        let mut prompt = told("b", "message");
        prompt
            .parts
            .extend(message("b2", "user", "done", vec![text("go on")]).parts);
        let messages = vec![reply("a", vec![call("bash")]), prompt, reply("c", vec![call("bash")])];
        let groups = group(&messages, 0, 3, &kinds(&[Kind::Commands, Kind::Messages]));

        assert_eq!(groups[0], [Group::Run(vec![at(0, 0), at(1, 0)])]);
        assert_eq!(groups[2], [Group::Part(at(2, 0))]);
    }
}
