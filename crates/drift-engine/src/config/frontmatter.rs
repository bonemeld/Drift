//! Permission rules in a front matter block: a JSON array, a YAML flow map, or nested `tool:` / `pattern:` lines.

use drift_base::frontmatter::unquote;
pub(crate) use drift_base::frontmatter::{Document, parse};

#[derive(Debug, PartialEq, thiserror::Error)]
pub(super) enum PermissionError {
    #[error("permissions must be an array of kind/pattern/decision rules")]
    InvalidArray,
    #[error("permission entries must name a rule")]
    UnnamedRule,
    #[error("permission pattern has no tool namespace")]
    MissingNamespace,
    #[error("unexpected `{0}` after the permission map")]
    TrailingCharacter(char),
    #[error("permission entry {0} needs a `:`")]
    MissingColon(String),
    #[error("a permission map must close with `}}`")]
    UnclosedMap,
    #[error("a permission map has an empty entry")]
    EmptyEntry,
    #[error("permission decisions must be allow, ask or deny")]
    InvalidDecision,
    #[error("permission must be a tool map")]
    NotToolMap,
}

/// Rules in the order written; `Config::agent_policy` makes the last match win.
pub(super) fn permissions(document: &Document) -> Result<Vec<crate::permission::Rule>, PermissionError> {
    let key = if document.fields.contains_key("permissions") {
        "permissions"
    } else {
        "permission"
    };
    if let Some(value) = document
        .fields
        .get(key)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        if value.starts_with('[') {
            return serde_json::from_str(value).map_err(|_| PermissionError::InvalidArray);
        }
        if value.starts_with('{') {
            return map_permissions(&Flow::parse(value)?);
        }
        return Ok(vec![rule("*", "*", unquote(value))?]);
    }
    let Some(lines) = document.nested(key) else {
        return Ok(Vec::new());
    };

    let base = lines
        .iter()
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut parent = None;
    let mut rules = Vec::new();

    for line in lines {
        let depth = line.len() - line.trim_start().len();
        let (name, value) = line.trim().rsplit_once(':').ok_or(PermissionError::UnnamedRule)?;
        let (name, value) = (unquote(name.trim()), unquote(value.trim()));
        if depth == base {
            parent = Some(name);
            if !value.is_empty() {
                rules.push(rule(name, "*", value)?);
            }
        } else {
            rules.push(rule(parent.ok_or(PermissionError::MissingNamespace)?, name, value)?);
        }
    }

    Ok(rules)
}

/// A YAML flow value (`{ edit: deny, bash: { "git *": allow } }`, JSON included), keys in the order written.
#[derive(Debug, PartialEq)]
enum Flow {
    Text(String),
    Map(Vec<(String, Flow)>),
}

impl Flow {
    fn parse(text: &str) -> Result<Self, PermissionError> {
        let mut chars = text.chars().peekable();
        let value = Self::value(&mut chars)?;
        skip_space(&mut chars);

        match chars.next() {
            None => Ok(value),
            Some(c) => Err(PermissionError::TrailingCharacter(c)),
        }
    }

    fn value(chars: &mut std::iter::Peekable<std::str::Chars>) -> Result<Self, PermissionError> {
        skip_space(chars);
        if chars.peek() != Some(&'{') {
            return scalar(chars, &[',', '}']).map(Flow::Text);
        }
        chars.next();
        let mut entries = Vec::new();
        loop {
            skip_space(chars);
            if chars.peek() == Some(&'}') {
                chars.next();
                return Ok(Flow::Map(entries));
            }
            let key = scalar(chars, &[':'])?;
            if chars.next() != Some(':') {
                return Err(PermissionError::MissingColon(key));
            }
            entries.push((key, Self::value(chars)?));
            skip_space(chars);
            match chars.next() {
                Some(',') => {}
                Some('}') => return Ok(Flow::Map(entries)),
                _ => return Err(PermissionError::UnclosedMap),
            }
        }
    }
}

fn skip_space(chars: &mut std::iter::Peekable<std::str::Chars>) {
    while chars.next_if(|character| character.is_whitespace()).is_some() {}
}

/// A quoted string, or bare text up to one of `ends`.
fn scalar(chars: &mut std::iter::Peekable<std::str::Chars>, ends: &[char]) -> Result<String, PermissionError> {
    skip_space(chars);
    if let Some(quote) = chars.next_if(|character| *character == '"' || *character == '\'') {
        let text: String = chars.by_ref().take_while(|character| *character != quote).collect();
        skip_space(chars);
        return Ok(text);
    }

    let mut text = String::new();
    while let Some(character) = chars.next_if(|next| !ends.contains(next) && *next != '}') {
        text.push(character);
    }

    let text = text.trim().to_string();
    if text.is_empty() {
        Err(PermissionError::EmptyEntry)
    } else {
        Ok(text)
    }
}

fn rule(kind: &str, pattern: &str, value: &str) -> Result<crate::permission::Rule, PermissionError> {
    let decision = match value {
        "allow" => crate::permission::Decision::Allow,
        "ask" => crate::permission::Decision::Ask,
        "deny" => crate::permission::Decision::Deny,
        _ => return Err(PermissionError::InvalidDecision),
    };

    Ok(crate::permission::Rule {
        kind: kind.into(),
        pattern: pattern.into(),
        decision,
    })
}

fn map_permissions(value: &Flow) -> Result<Vec<crate::permission::Rule>, PermissionError> {
    let Flow::Map(kinds) = value else {
        return Err(PermissionError::NotToolMap);
    };

    let mut rules = Vec::new();
    for (kind, value) in kinds {
        match value {
            Flow::Text(decision) => rules.push(rule(kind, "*", decision)?),
            Flow::Map(patterns) => {
                for (pattern, decision) in patterns {
                    let Flow::Text(decision) = decision else {
                        return Err(PermissionError::InvalidDecision);
                    };
                    rules.push(rule(kind, pattern, decision)?);
                }
            }
        }
    }

    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_maps_keep_namespaces_and_specific_pattern_overrides() {
        let doc = parse(
            "---\npermission:\n  read:\n    \"*\": allow\n    \"private*\": deny\n  bash: ask\nvariant: high\n---\nbody",
        );
        let rules = permissions(&doc).unwrap().into_iter().rev().collect();
        let policy = crate::permission::Policy {
            rules,
            ..Default::default()
        };
        assert_eq!(
            policy.explicit(&crate::tool::Ask::new("read", "private.txt", "")),
            Some(crate::permission::Decision::Deny)
        );
        assert_eq!(
            policy.explicit(&crate::tool::Ask::new("read", "other.txt", "")),
            Some(crate::permission::Decision::Allow)
        );
        assert_eq!(
            policy.explicit(&crate::tool::Ask::new("bash", "git status", "")),
            Some(crate::permission::Decision::Ask)
        );
        assert_eq!(doc.field("variant").as_deref(), Some("high"));
        assert!(permissions(&parse("---\npermission: {\"read\":\"invalid\"}\n---\n")).is_err());
    }

    #[test]
    fn yaml_flow_maps_are_read_and_the_last_matching_entry_wins() {
        use crate::permission::Decision;
        let decide = |head: &str, kind: &str, target: &str| {
            let rules = permissions(&parse(&format!("---\n{head}\n---\n")))
                .unwrap()
                .into_iter()
                .rev()
                .collect();
            crate::permission::Policy {
                rules,
                ..Default::default()
            }
            .explicit(&crate::tool::Ask::new(kind, target, ""))
        };
        let flow = "permission: { edit: deny, bash: { \"*\": ask, 'git *': allow } }";
        assert_eq!(decide(flow, "edit", "a.rs"), Some(Decision::Deny));
        assert_eq!(
            decide(flow, "bash", "git status"),
            Some(Decision::Allow),
            "written after `*`, so it wins"
        );
        assert_eq!(decide(flow, "bash", "rm -rf x"), Some(Decision::Ask));
        let reversed = "permission: { bash: { 'git *': allow, \"*\": ask } }";
        assert_eq!(
            decide(reversed, "bash", "git status"),
            Some(Decision::Ask),
            "as in opencode, a later `*` overrides"
        );
        assert_eq!(
            decide("permission: {\"bash\": {\"*\": \"deny\"}}", "bash", "ls"),
            Some(Decision::Deny),
            "JSON is a flow map too"
        );
        assert_eq!(
            decide("permission:\n  \"*\": ask\n  read: allow", "read", "a"),
            Some(Decision::Allow)
        );
        assert!(permissions(&parse("---\npermission: { edit: deny\n---\n")).is_err());
    }
}
