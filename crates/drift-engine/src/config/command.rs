use super::{Skill, arguments};
pub use drift_types::config::command::{Command, highest_placeholder, split_arguments};

/// Takes the usage and choices `skill` documents, keeping its own template and settings.
pub(super) fn document(command: &mut Command, skill: &Skill) {
    (command.usage, command.subcommands) =
        arguments::skill_arguments(&skill.name, &skill.instructions, skill.argument_hint.as_deref());
}
