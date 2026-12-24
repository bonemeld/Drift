//! Colours for the code in diffs. The kit colours its own code blocks and nothing else, so diffs are parsed here, on
//! a thread of their own: a diff is drawn plain first and in colour once its lines are read.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::App;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Which bytes of a text have which of the theme's names, in order and apart.
pub type Names = Vec<(Range<usize>, &'static str)>;

/// What HLSL and Slang are read as, which no syntax of their own comes with.
const SHADERS: &str = "cpp";

/// More texts than this and all are let go; those on screen are read again.
const KEPT: usize = 512;

/// The theme's name for a scope that starts so; the first that fits wins, and an empty one leaves it to the scope
/// around it.
const SCOPES: [(&str, &str); 58] = [
    ("punctuation.definition.string", ""),
    ("punctuation.definition.comment", ""),
    ("comment", "comment"),
    ("constant.character.escape", "string.escape"),
    ("string.regexp", "string.regex"),
    ("string", "string"),
    ("constant.numeric", "number"),
    ("constant", "constant"),
    ("support.constant", "constant"),
    ("entity.name.constant", "constant"),
    ("keyword.operator", "operator"),
    ("meta.preprocessor", "preproc"),
    ("keyword", "keyword"),
    ("storage.modifier", "keyword"),
    ("storage.type.class", "keyword"),
    ("storage.type.enum", "keyword"),
    ("storage.type.function", "keyword"),
    ("storage.type.impl", "keyword"),
    ("storage.type.interface", "keyword"),
    ("storage.type.module", "keyword"),
    ("storage.type.namespace", "keyword"),
    ("storage.type.struct", "keyword"),
    ("storage.type.trait", "keyword"),
    ("storage.type.type", "keyword"),
    ("storage.type.let", "keyword"),
    ("storage.type.var", "keyword"),
    ("storage.type.const", "keyword"),
    ("storage.type.js", "keyword"),
    ("storage.type.ts", "keyword"),
    ("storage", "type"),
    ("entity.name.function", "function"),
    ("support.function", "function"),
    ("variable.function", "function"),
    ("meta.function-call", "function"),
    ("entity.name.tag", "tag"),
    ("entity.name.section", "title"),
    ("entity.name.label", "keyword"),
    ("entity.name.type", "type"),
    ("entity.name.class", "type"),
    ("entity.name.struct", "type"),
    ("entity.name.enum", "type"),
    ("entity.name.trait", "type"),
    ("entity.name.interface", "type"),
    ("entity.other.inherited-class", "type"),
    ("entity.other.attribute-name", "attribute"),
    ("support.type.property-name", "property"),
    ("support.type", "type"),
    ("support.class", "type"),
    ("variable.language", "constant"),
    ("variable.other.member", "property"),
    ("variable.other.property", "property"),
    ("support.variable.property", "property"),
    ("meta.mapping.key", "property"),
    ("variable", "variable"),
    ("markup.heading", "title"),
    ("markup.raw", "string"),
    ("markup.underline.link", "string"),
    ("markup.quote", "comment"),
];

struct Job {
    id: String,
    language: String,
    text: String,
}

struct Read {
    /// How long the text was that `names` are of, and whether a newer one is being read.
    of: usize,
    waiting: bool,
    names: Arc<Names>,
}

struct Reader {
    jobs: UnboundedSender<Job>,
    read: Mutex<HashMap<String, Read>>,
}

static READER: OnceLock<Reader> = OnceLock::new();

/// Starts reading, drawing the windows again each time a text has its colours.
pub fn start(cx: &mut App) {
    let (jobs, taken) = unbounded_channel();
    let reader = Reader {
        jobs,
        read: Mutex::default(),
    };
    if READER.set(reader).is_err() {
        return;
    }
    let (done, mut read) = unbounded_channel();
    cx.background_executor().spawn(work(taken, done)).detach();
    cx.spawn(async move |cx| {
        while read.recv().await.is_some() {
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

async fn work(mut jobs: UnboundedReceiver<Job>, done: UnboundedSender<()>) {
    // Takes tens of milliseconds and some megabytes, so not until something needs it.
    let mut syntaxes = None;
    while let Some(job) = jobs.recv().await {
        let syntaxes = syntaxes.get_or_insert_with(two_face::syntax::extra_newlines);
        let names = syntax(syntaxes, &job.language).map_or_else(Vec::new, |syntax| parse(syntaxes, syntax, &job.text));
        let Some(reader) = READER.get() else { return };
        let read = Read {
            of: job.text.len(),
            waiting: false,
            names: Arc::new(names),
        };
        reader.read.lock().unwrap().insert(job.id, read);
        if done.send(()).is_err() {
            return;
        }
    }
}

/// The names in `text`, the file at `path`. The newest read under `id` serves while it grows, as what is written is
/// only ever added to.
pub fn names(id: String, path: &str, text: &str) -> Arc<Names> {
    let Some(reader) = READER.get().filter(|_| !path.is_empty()) else {
        return Arc::default();
    };
    let mut read = reader.read.lock().unwrap();
    if read.len() > KEPT {
        read.clear();
    }
    let known = read.entry(id.clone()).or_insert_with(|| Read {
        of: 0,
        waiting: false,
        names: Arc::default(),
    });
    if known.of != text.len() && !known.waiting {
        known.waiting = true;
        let job = Job {
            id,
            language: language(path).to_string(),
            text: text.to_string(),
        };
        reader.jobs.send(job).ok();
    }
    known.names.clone()
}

/// What names a file's language: its ending, or its whole name when it has none.
fn language(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ending = name.rsplit_once('.').map_or(name, |(_, ending)| ending);
    match ending {
        "hlsl" | "hlsli" | "fx" | "slang" => SHADERS,
        "jsonc" | "json5" => "json",
        "mts" | "cts" => "ts",
        "mjs" | "cjs" => "js",
        ending => ending,
    }
}

/// What a fence `language` is called: the shader languages by their own names, which [`fences`] took from them.
pub fn called(language: &str) -> &str {
    match language {
        "hxx" => "hlsl",
        "h++" => "slang",
        language => language,
    }
}

/// `text`, Markdown, with its fences of shader code under rarer names for what they are read as, C++; every byte
/// keeps its place.
pub fn fences(text: &str) -> Cow<'_, str> {
    if !text.contains("```hlsl") && !text.contains("```slang") {
        return text.into();
    }
    text.replace("```hlsl", "```hxx ")
        .replace("```slang", "```h++  ")
        .into()
}

fn syntax<'a>(syntaxes: &'a SyntaxSet, language: &str) -> Option<&'a SyntaxReference> {
    syntaxes
        .find_syntax_by_token(language)
        .filter(|syntax| syntax.name != "Plain Text")
}

fn name_of(scope: Scope) -> Option<&'static str> {
    let scope = scope.build_string();
    SCOPES
        .iter()
        .find(|(start, _)| {
            scope
                .strip_prefix(start)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
        .map(|(_, name)| *name)
        .filter(|name| !name.is_empty())
}

fn parse(syntaxes: &SyntaxSet, syntax: &SyntaxReference, text: &str) -> Names {
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut known = HashMap::new();
    let mut names = Names::new();
    let mut start = 0;
    let mut push = |range: Range<usize>, scopes: &ScopeStack| {
        let innermost = |scope: &Scope| *known.entry(*scope).or_insert_with(|| name_of(*scope));
        let name = scopes.scopes.iter().rev().find_map(innermost);
        if let Some(name) = name.filter(|_| !range.is_empty()) {
            names.push((range, name));
        }
    };
    for line in LinesWithEndings::from(text) {
        if let Ok(changes) = parser.parse_line(line, syntaxes) {
            let mut at = 0;
            for (index, change) in changes {
                push(start + at..start + index, &scopes);
                scopes.apply(&change).ok();
                at = index;
            }
            push(start + at..start + line.len(), &scopes);
        }
        start += line.len();
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_named_by_its_files_ending() {
        assert_eq!(language("C:\\a\\shader.slang"), "cpp");
        assert_eq!(fences("a\n```slang\nfloat4 b;\n```"), "a\n```h++  \nfloat4 b;\n```");
        assert_eq!(language("src/Makefile"), "Makefile");
        assert_eq!(language("a/b.test.mts"), "ts");

        let syntaxes = two_face::syntax::extra_newlines();
        let text = "// say\nconst a: string = `hi ${name}`;\nreturn 4;\n";
        let names = parse(&syntaxes, syntax(&syntaxes, "ts").unwrap(), text);
        let named = |word: &str| {
            let at = text.find(word).unwrap();
            names
                .iter()
                .find(|(range, _)| range.contains(&at))
                .map(|(_, name)| *name)
        };
        assert_eq!(named("say"), Some("comment"));
        assert_eq!(named("const"), Some("keyword"));
        assert_eq!(named("hi"), Some("string"));
        assert_eq!(named("return"), Some("keyword"));
        assert_eq!(named("4"), Some("number"));
        for language in [
            "hxx", "h++", "rs", "tsx", "py", "glsl", "json", "toml", "cpp", "Makefile", "go", "cs",
        ] {
            assert!(syntax(&syntaxes, language).is_some(), "{language}");
        }
    }
}
