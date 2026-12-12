//! The system prompt Antigravity 2.40 gives its agent, with its user's parts filled in from what this machine holds:
//! the skills in Antigravity's folders and the user's, the workspace's rules, and where the conversation works.

use std::path::{Path, PathBuf};

/// Rules past this many bytes are cut at the last line before it, as Antigravity cuts them.
const RULES_BYTES: usize = 24_000;
/// The rule files Antigravity reads from a workspace's top folder.
const RULE_FILES: [&str; 2] = ["AGENTS.md", "GEMINI.md"];

/// What a conversation's prompt says about where it is.
pub(crate) struct Facts<'a> {
    pub workspace: &'a Path,
    pub session_id: &'a str,
}

/// The whole prompt for a conversation's own agent.
pub(crate) fn render(facts: &Facts) -> String {
    include_str!("prompt.txt")
        .replace("{skills}", &skills(facts.workspace, true))
        .replace("{user_rules}", &rules(facts.workspace))
        .replace("{user_information}", &information(facts))
}

/// Antigravity's own home, where its skills and its conversations' artifacts are.
fn home() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    base.join(".gemini").join("antigravity")
}

/// A workspace path as Antigravity writes it: Windows separators, the drive letter in lower case.
fn shown(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(drive), Some(':')) => format!("{}{}", drive.to_ascii_lowercase(), &text[1..]),
        _ => text,
    }
}

fn information(facts: &Facts) -> String {
    let workspace = shown(facts.workspace);
    let conversation = super::conversation_id(facts.session_id);
    let home = home();
    let artifacts = home.join("brain").join(&conversation);
    format!(
        "<user_information>\nThe USER's OS version is {os}.\nActive Workspaces:\n- {workspace}\nCommand Working Directory: {workspace}\nFiles relating to the user's requests should be written in the locations listed above. Avoid writing project files to tmp, in the .gemini dir, or directly to the Desktop and similar folders unless explicitly asked.\nApp Data Directory: {home}\nConversation ID: {conversation}\nArtifact Directory Path: {artifacts}\n</user_information>",
        os = std::env::consts::OS,
        home = home.display(),
        artifacts = artifacts.display(),
    )
}

/// Antigravity's own skills (a conversation's agent only) and the user's, by name, each with its `SKILL.md`.
fn skills(workspace: &Path, builtin: bool) -> String {
    let user_home = home()
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut folders = Vec::new();
    if builtin {
        folders.push(home().join("builtin").join("skills"));
    }
    folders.extend([
        user_home.join(".agents").join("skills"),
        home().join("skills"),
        workspace.join(".agents").join("skills"),
    ]);
    let mut listed: Vec<(String, String, String)> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| skill(&entry.path().join("SKILL.md")))
        .collect();
    listed.sort();
    listed.dedup_by(|later, earlier| later.0 == earlier.0);
    let lines = listed.iter().fold(String::new(), |lines, (name, path, description)| {
        lines
            + &format!(
                "- {name} ({path}): {description}
"
            )
    });

    format!(
        "<skills>\n\nIf a skill seems relevant to your current task, you MUST read its `SKILL.md` instructions before proceeding. You may skip this step only if you are delegating the skill-related task to a subagent that will read and follow the instructions itself.\n\nWhen viewing these skill files, always use the exact path provided in the \"Available skills\" list below.\n\nAvailable skills:\n{lines}\n\n</skills>"
    )
}

/// A skill's name, `SKILL.md` and description, unless it is one only the user may start.
fn skill(file: &Path) -> Option<(String, String, String)> {
    let text = std::fs::read_to_string(file).ok()?;
    let doc = crate::config::frontmatter::parse(&text);
    if doc.field("disable-model-invocation").as_deref() == Some("true") {
        return None;
    }
    let folder = file.parent()?.file_name()?.to_string_lossy().into_owned();
    // Behind experiments that are off for consumer accounts.
    if ["permissioned-github", "swarm_narrator"].contains(&folder.as_str()) {
        return None;
    }
    let name = doc.field("name").unwrap_or(folder);
    let description = doc.field("description").unwrap_or_default();

    Some((name, file.display().to_string(), description))
}

/// The workspace's rule files, each cut as Antigravity cuts a long one.
fn rules(workspace: &Path) -> String {
    let files: String = RULE_FILES
        .iter()
        .map(|name| workspace.join(name))
        .filter_map(|path| {
            std::fs::read_to_string(&path)
                .ok()
                .map(|text| rule(&shown(&path), &text))
        })
        .collect();

    format!(
        "<user_rules>\nThe following are user-defined rules that you MUST ALWAYS FOLLOW WITHOUT ANY EXCEPTION. These rules take precedence over any other instructions.\nReview them carefully and always take them into account when you generate responses and code:\n{files}</user_rules>"
    )
}

fn rule(path: &str, text: &str) -> String {
    let (kept, marker) = if text.len() > RULES_BYTES {
        let cut = text[..RULES_BYTES].rfind('\n').map_or(0, |at| at + 1);
        (&text[..cut], format!("<truncated {} bytes>\n", text.len() - cut + 1))
    } else {
        (text, String::new())
    };
    let ending = if kept.is_empty() || kept.ends_with('\n') {
        ""
    } else {
        "\n"
    };

    format!("<RULE[{path}]>\n{kept}{ending}{marker}</RULE[{path}]>\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_rule_file_is_cut_at_the_last_line_before_24000_bytes_as_antigravity_cut_one() {
        let line = format!("{}\n", "x".repeat(99));
        let text = line.repeat(490);

        let cut = rule("e:\\w\\AGENTS.md", &text);
        assert!(cut.starts_with("<RULE[e:\\w\\AGENTS.md]>\n"));
        assert!(cut.ends_with(&format!(
            "{line}<truncated {} bytes>\n</RULE[e:\\w\\AGENTS.md]>\n",
            49_000 - 24_000 + 1
        )));
        assert_eq!(shown(Path::new("E:/Gta6")), "e:\\Gta6");
    }

    #[test]
    fn the_prompt_keeps_antigravity_s_sections_and_fills_its_user_s() {
        let dir = std::env::temp_dir().join(format!("drift-antigravity-prompt-{}", crate::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "Be brief.\n").unwrap();

        let prompt = render(&Facts {
            workspace: &dir,
            session_id: "ses_a",
        });
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(prompt.starts_with("<identity>\nYou are Antigravity, a powerful agentic AI assistant"));
        assert!(prompt.contains("\n<RULE["), "{}", &prompt[..200]);
        assert!(prompt.contains("]>\nBe brief.\n</RULE["));
        let conversation = super::super::conversation_id("ses_a");
        assert!(prompt.ends_with(&format!(
            "Conversation ID: {conversation}\nArtifact Directory Path: {}\n</user_information>",
            home().join("brain").join(&conversation).display()
        )));
        for section in [
            "<terminal_sandbox>",
            "<artifacts>",
            "<subagents>",
            "<skills>",
            "<featured_plugins>",
            "<user_rules>",
            "<messaging>",
        ] {
            assert!(prompt.contains(section), "{section} missing");
        }
    }
}
