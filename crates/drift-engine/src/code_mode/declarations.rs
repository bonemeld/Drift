//! JSON Schema as the TypeScript `exec`'s description declares each nested tool with, in Codex's Legacy format.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// A declaration past this many bytes is `unknown`, as Codex caps one tool's schema.
const MAX_BYTES: usize = 16_000;
/// Work allowed while rendering, so repeated references cannot build huge strings before the cap applies.
const MAX_WORK: usize = MAX_BYTES * 4;
/// One recursive shape is shown, then `unknown`, so a cyclic schema stays finite.
const MAX_REF_DEPTH: usize = 2;
const MAX_REFS: usize = 32;

/// The schema as a TypeScript type, `unknown` when it is too large to show.
pub(crate) fn typescript(schema: &Value) -> String {
    let mut renderer = Renderer {
        root: schema,
        work: MAX_WORK,
        refs: MAX_REFS,
        active: BTreeMap::new(),
    };
    let rendered = renderer.render(schema).to_string();

    if rendered.len() > MAX_BYTES || renderer.work == 0 {
        "unknown".into()
    } else {
        rendered
    }
}

/// A valid JavaScript identifier for a tool name: every other character becomes `_`.
pub(crate) fn identifier(name: &str) -> String {
    let identifier: String = name
        .chars()
        .enumerate()
        .map(|(index, char)| {
            let valid =
                char == '_' || char == '$' || char.is_ascii_alphabetic() || (index > 0 && char.is_ascii_digit());
            if valid { char } else { '_' }
        })
        .collect();

    if identifier.is_empty() { "_".into() } else { identifier }
}

#[derive(Debug, PartialEq)]
enum Type {
    Atom(String),
    Union(Vec<Type>),
}

impl Type {
    fn atom(source: impl Into<String>) -> Self {
        Self::Atom(source.into())
    }

    fn unknown() -> Self {
        Self::atom("unknown")
    }

    fn is_unknown(&self) -> bool {
        matches!(self, Self::Atom(source) if source == "unknown")
    }

    fn union(mut terms: Vec<Self>) -> Self {
        match terms.len() {
            1 => terms.remove(0),
            _ => Self::Union(terms),
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Atom(source) => formatter.write_str(source),
            Self::Union(terms) => {
                for (index, term) in terms.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(" | ")?;
                    }
                    write!(formatter, "{term}")?;
                }
                Ok(())
            }
        }
    }
}

struct Renderer<'a> {
    root: &'a Value,
    work: usize,
    refs: usize,
    active: BTreeMap<String, usize>,
}

impl Renderer<'_> {
    fn render(&mut self, schema: &Value) -> Type {
        if self.work == 0 {
            return Type::unknown();
        }
        let rendered = match schema {
            Value::Bool(false) => Type::atom("never"),
            Value::Object(map) => self.render_map(map),
            _ => Type::unknown(),
        };

        self.spend(rendered)
    }

    fn spend(&mut self, rendered: Type) -> Type {
        let bytes = rendered.to_string().len();
        if bytes > self.work {
            self.work = 0;
            return Type::unknown();
        }
        self.work -= bytes;

        rendered
    }

    fn render_map(&mut self, map: &Map<String, Value>) -> Type {
        if map.contains_key("$ref") {
            return self.render_ref(map);
        }
        if let Some(value) = map.get("const") {
            return Type::atom(literal(value));
        }
        if let Some(values) = map
            .get("enum")
            .and_then(Value::as_array)
            .filter(|values| !values.is_empty())
        {
            return Type::union(values.iter().map(|value| Type::atom(literal(value))).collect());
        }
        for key in ["anyOf", "oneOf", "allOf"] {
            let Some(variants) = map
                .get(key)
                .and_then(Value::as_array)
                .filter(|variants| !variants.is_empty())
            else {
                continue;
            };
            let parts: Vec<Type> = variants.iter().map(|variant| self.render(variant)).collect();
            return if key == "allOf" {
                all_of(parts)
            } else {
                Type::union(parts)
            };
        }

        self.render_base(map)
    }

    fn render_base(&mut self, map: &Map<String, Value>) -> Type {
        match map.get("type") {
            Some(Value::Array(types)) if types.iter().any(Value::is_string) => {
                let types: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
                Type::union(types.into_iter().map(|kind| self.render_keyword(map, kind)).collect())
            }
            Some(Value::String(kind)) => self.render_keyword(map, kind),
            _ if ["properties", "additionalProperties", "required"]
                .iter()
                .any(|key| map.contains_key(*key)) =>
            {
                self.render_object(map)
            }
            _ if map.contains_key("items") || map.contains_key("prefixItems") => self.render_array(map),
            _ => Type::unknown(),
        }
    }

    fn render_keyword(&mut self, map: &Map<String, Value>, kind: &str) -> Type {
        match kind {
            "string" | "boolean" | "null" => Type::atom(kind),
            "number" | "integer" => Type::atom("number"),
            "array" => self.render_array(map),
            "object" => self.render_object(map),
            _ => Type::unknown(),
        }
    }

    fn render_array(&mut self, map: &Map<String, Value>) -> Type {
        if let Some(items) = map.get("items") {
            let item = self.render(items);
            return Type::atom(format!("Array<{item}>"));
        }
        let tuple: Vec<String> = map
            .get("prefixItems")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| self.render(item).to_string())
            .collect();

        if tuple.is_empty() {
            Type::atom("unknown[]")
        } else {
            Type::atom(format!("[{}]", tuple.join(", ")))
        }
    }

    fn render_object(&mut self, map: &Map<String, Value>) -> Type {
        let required: Vec<&str> = map
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let empty = Map::new();
        let properties = map.get("properties").and_then(Value::as_object).unwrap_or(&empty);
        let sorted: BTreeMap<&str, &Value> = properties.iter().map(|(name, value)| (name.as_str(), value)).collect();
        let described = sorted.values().any(|value| description(value).is_some());

        let mut lines = Vec::new();
        for (name, value) in sorted {
            if described {
                let comments = description(value).into_iter().flat_map(str::lines).map(str::trim);
                lines.extend(
                    comments
                        .filter(|line| !line.is_empty())
                        .map(|line| format!("  // {line}")),
                );
            }
            let optional = if required.contains(&name) { "" } else { "?" };
            let property = format!("{}{optional}: {};", property_name(name), self.render(value));
            lines.push(if described { format!("  {property}") } else { property });
        }
        if let Some(extra) = self.additional(map, properties) {
            lines.push(if described { format!("  {extra}") } else { extra });
        }

        match (described, lines.is_empty()) {
            (true, _) => Type::atom(format!("{{\n{}\n}}", lines.join("\n"))),
            (false, true) => Type::atom("{}"),
            (false, false) => Type::atom(format!("{{ {} }}", lines.join(" "))),
        }
    }

    /// The index signature for keys the schema does not name, when it allows any.
    fn additional(&mut self, map: &Map<String, Value>, properties: &Map<String, Value>) -> Option<String> {
        let value = match map.get("additionalProperties") {
            Some(Value::Bool(false)) => return None,
            Some(Value::Bool(true)) => Type::unknown(),
            Some(schema) => self.render(schema),
            None if properties.is_empty() => Type::unknown(),
            None => return None,
        };

        Some(format!("[key: string]: {value};"))
    }

    fn render_ref(&mut self, map: &Map<String, Value>) -> Type {
        let referenced = self.follow(map["$ref"].as_str().unwrap_or_default());
        let siblings: Map<String, Value> = map
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "$ref" | "$defs" | "definitions" | "description"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if siblings.is_empty() {
            return referenced;
        }

        let sibling = self.render_map(&siblings);
        match (referenced.is_unknown(), sibling.is_unknown()) {
            (true, _) => sibling,
            (_, true) => referenced,
            _ => Type::atom(format!("({referenced}) & ({sibling})")),
        }
    }

    /// The type a local `#/...` reference points at, `unknown` past the recursion and reference limits.
    fn follow(&mut self, reference: &str) -> Type {
        let Some(pointer) = reference.strip_prefix('#').map(|pointer| pointer.replace("%25", "%")) else {
            return Type::unknown();
        };
        let depth = self.active.get(&pointer).copied().unwrap_or_default();
        let root = self.root;
        let target = if pointer.is_empty() {
            Some(root)
        } else {
            root.pointer(&pointer)
        };
        let Some(target) = target.filter(|_| depth < MAX_REF_DEPTH && self.refs > 0) else {
            return Type::unknown();
        };

        self.refs -= 1;
        self.active.insert(pointer.clone(), depth + 1);
        let rendered = self.render(target);
        self.active.insert(pointer, depth);

        rendered
    }
}

/// `allOf` joined as Codex's Legacy format writes it, with unions in parentheses.
fn all_of(parts: Vec<Type>) -> Type {
    let parts: Vec<String> = parts
        .into_iter()
        .map(|part| match part {
            Type::Union(_) => format!("({part})"),
            Type::Atom(source) => source,
        })
        .collect();

    Type::atom(parts.join(" & "))
}

fn description(schema: &Value) -> Option<&str> {
    schema
        .get("description")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn property_name(name: &str) -> String {
    if identifier(name) == name {
        name.into()
    } else {
        Value::String(name.into()).to_string()
    }
}

fn literal(value: &Value) -> String {
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_schema_reads_as_codex_declares_it() {
        let schema = json!({
            "type": "object",
            "properties": {
                "cmd": { "type": "string", "description": "Shell command to execute." },
                "prefix_rule": { "type": "array", "items": { "type": "string" } },
                "sandbox": { "type": "string", "enum": ["use_default", "require_escalated"] },
                "yield_time_ms": { "type": "integer" }
            },
            "required": ["cmd"]
        });

        assert_eq!(
            typescript(&schema),
            "{\n  // Shell command to execute.\n  cmd: string;\n  prefix_rule?: Array<string>;\n  \
             sandbox?: \"use_default\" | \"require_escalated\";\n  yield_time_ms?: number;\n}"
        );
        let plain = json!({ "type": "object", "properties": { "a b": { "type": ["string", "null"] } } });
        assert_eq!(typescript(&plain), "{ \"a b\"?: string | null; }");
        assert_eq!(typescript(&json!({ "type": "object" })), "{ [key: string]: unknown; }");
        assert_eq!(typescript(&json!({})), "unknown");
    }

    #[test]
    fn references_expand_once_and_cycles_end_in_unknown() {
        let schema = json!({
            "type": "object",
            "properties": { "node": { "$ref": "#/$defs/node" } },
            "$defs": { "node": { "type": "object", "properties": { "next": { "$ref": "#/$defs/node" } } } }
        });

        assert_eq!(typescript(&schema), "{ node?: { next?: { next?: unknown; }; }; }");
        let all = json!({ "allOf": [{ "type": "string" }, { "enum": [1, 2] }] });
        assert_eq!(typescript(&all), "string & (1 | 2)");
    }

    #[test]
    fn identifiers_replace_what_javascript_cannot_name() {
        assert_eq!(identifier("mcp.server/tool-1"), "mcp_server_tool_1");
        assert_eq!(identifier("1st"), "_st");
        assert_eq!(identifier(""), "_");
    }
}
