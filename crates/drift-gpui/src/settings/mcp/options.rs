//! The ways a registry's entry can be run, what each asks to be typed, and the config that makes. An entry's text goes
//! into a command line, so one that is not plainly a package, an image, a flag or an https address is refused.

use std::collections::{BTreeMap, HashMap, HashSet};

use drift_types::mcp::directory::{Argument, ArgumentKind, DirectoryServer, Input, Named, Package, Remote, RemoteKind};
use drift_types::mcp::server::ServerConfigInput;

/// One thing to type: a header, a variable, or a placeholder in either.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub secret: bool,
    pub required: bool,
    pub default: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstallKind {
    Remote,
    Npm,
    Pypi,
    Docker,
}

/// One way to run a server.
#[derive(Clone, Debug)]
pub struct InstallOption {
    pub kind: InstallKind,
    /// A remote's transport, or a package's version: `latest` when the entry pins none.
    pub detail: String,
    pub fields: Vec<Field>,
    recipe: Recipe,
}

#[derive(Clone, Debug)]
enum Recipe {
    Remote {
        kind: RemoteKind,
        url: Part,
        headers: Vec<Part>,
    },
    Package {
        reference: String,
        before: Vec<Word>,
        after: Vec<Word>,
        environment: Vec<Part>,
    },
}

#[derive(Clone, Debug)]
struct Part {
    name: String,
    required: bool,
    filling: Filling,
}

#[derive(Clone, Debug)]
enum Filling {
    Typed(Field),
    Template {
        text: String,
        /// The placeholders the entry itself fills.
        fixed: HashMap<String, String>,
        /// The placeholders to type, by name.
        asked: Vec<(String, Field)>,
    },
}

/// An argument: a flag alone, a word, or a flag and its value.
#[derive(Clone, Debug)]
struct Word {
    /// Empty for a positional one.
    flag: String,
    part: Option<Part>,
}

/// A required value is missing, or what was typed cannot be used.
struct Unusable;

type Typed = HashMap<String, String>;

/// Every way Drift can run `server`, remotes first.
pub fn options(server: &DirectoryServer) -> Vec<InstallOption> {
    let remotes = server.remotes.iter().filter_map(remote);
    let packages = server.packages.iter().enumerate();
    let packages = packages.filter_map(|(at, item)| package(item, at));
    remotes.chain(packages).collect()
}

/// The option to offer first: the first that needs nothing typed, else the first.
pub fn preferred(options: &[InstallOption]) -> usize {
    options.iter().position(|option| !option.needs_typing()).unwrap_or(0)
}

impl InstallOption {
    pub fn needs_typing(&self) -> bool {
        self.fields.iter().any(|field| field.required)
    }

    /// The config with what was typed in it, by field key; none while something required is missing or unusable.
    pub fn build(&self, typed: &Typed) -> Option<ServerConfigInput> {
        match &self.recipe {
            Recipe::Remote { kind, url, headers } => build_remote(*kind, (url, headers), typed),
            Recipe::Package {
                reference,
                before,
                after,
                environment,
            } => build_package(self.kind, reference, (before, after, environment), typed),
        }
        .ok()
    }
}

fn kept(values: BTreeMap<String, String>) -> BTreeMap<String, Option<String>> {
    values.into_iter().map(|(name, value)| (name, Some(value))).collect()
}

fn build_remote(
    kind: RemoteKind,
    (url, headers): (&Part, &[Part]),
    typed: &Typed,
) -> Result<ServerConfigInput, Unusable> {
    let url = url.fill(typed)?.filter(|url| safe_url(url)).ok_or(Unusable)?;
    let mut headers = filled(headers, typed)?;
    for (name, value) in &mut headers {
        // A key typed alone is sent as a bearer token.
        if name.eq_ignore_ascii_case("authorization") && !value.trim().contains(char::is_whitespace) {
            *value = format!("Bearer {}", value.trim());
        }
    }
    let headers = kept(headers);
    Ok(match kind {
        RemoteKind::StreamableHttp => ServerConfigInput::Http {
            url,
            headers,
            oauth: None,
            timeout_seconds: None,
        },
        RemoteKind::Sse => ServerConfigInput::Sse {
            url,
            headers,
            oauth: None,
            timeout_seconds: None,
        },
    })
}

fn build_package(
    kind: InstallKind,
    reference: &str,
    (before, after, environment): (&[Word], &[Word], &[Part]),
    typed: &Typed,
) -> Result<ServerConfigInput, Unusable> {
    let mut environment = filled(environment, typed)?;
    let mut before = words(before, typed)?;
    let mut after = words(after, typed)?;
    let mut args = Vec::new();
    let command = match kind {
        InstallKind::Npm => {
            // Without it npx asks before fetching, on the server's own input.
            if !before.iter().any(|word| word == "-y") {
                args.push("-y".to_string());
            }
            "npx"
        }
        InstallKind::Docker => {
            before = into_environment(before, &mut environment);
            args.extend(["run", "-i", "--rm"].map(str::to_string));
            args.extend(environment.keys().flat_map(|name| ["-e".to_string(), name.clone()]));
            "docker"
        }
        InstallKind::Pypi => "uvx",
        InstallKind::Remote => return Err(Unusable),
    };
    // After `uvx --from <source>` the entry names the command itself.
    let named = kind == InstallKind::Pypi
        && before
            .iter()
            .any(|word| word == "--from" || word.starts_with("--from="));
    args.append(&mut before);
    if !named {
        args.push(reference.to_string());
    }
    args.append(&mut after);
    Ok(ServerConfigInput::Stdio {
        command: command.into(),
        args,
        env: kept(environment),
        cwd: None,
        timeout_seconds: None,
    })
}

/// Moves docker's `-e NAME=value` into the server's environment, where it is kept secret; docker passes it on by name.
fn into_environment(words: Vec<String>, environment: &mut BTreeMap<String, String>) -> Vec<String> {
    let pair = |text: &str| {
        let (name, value) = text.split_once('=')?;
        environment_name(name).then(|| (name.to_string(), value.to_string()))
    };
    let mut kept = Vec::new();
    let mut words = words.into_iter().peekable();
    while let Some(word) = words.next() {
        let split = matches!(word.as_str(), "-e" | "--env");
        let found = match split {
            true => words.peek().and_then(|next| pair(next)),
            false => word.strip_prefix("--env=").and_then(pair),
        };
        match found {
            Some((name, value)) => {
                environment.insert(name, value);
                if split {
                    words.next();
                }
            }
            None => kept.push(word),
        }
    }
    kept
}

/// Headers or an environment: an optional one left empty is left out.
fn filled(parts: &[Part], typed: &Typed) -> Result<BTreeMap<String, String>, Unusable> {
    let mut values = BTreeMap::new();
    for part in parts {
        if let Some(value) = part.value(typed)?
            && values.insert(part.name.clone(), value).is_some()
        {
            return Err(Unusable);
        }
    }
    Ok(values)
}

/// A flag of two dashes takes its value after `=`, one of a single dash as the next word.
fn words(words: &[Word], typed: &Typed) -> Result<Vec<String>, Unusable> {
    let mut out = Vec::new();
    for word in words {
        let Some(part) = &word.part else {
            out.push(word.flag.clone());
            continue;
        };
        let Some(value) = part.value(typed)? else { continue };
        match word.flag.as_str() {
            "" if value.starts_with('-') => return Err(Unusable),
            "" => out.push(value),
            flag if value.is_empty() => out.push(flag.to_string()),
            flag if flag.starts_with("--") => out.push(format!("{flag}={value}")),
            flag => out.extend([flag.to_string(), value]),
        }
    }
    Ok(out)
}

fn typed_in(typed: &Typed, field: &Field) -> Option<String> {
    let value = typed
        .get(&field.key)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    value
        .or(field.default.as_deref().filter(|value| !value.is_empty()))
        .map(str::to_string)
}

impl Part {
    /// The value, or none for an optional one left empty.
    fn value(&self, typed: &Typed) -> Result<Option<String>, Unusable> {
        match self.fill(typed)? {
            None if self.required => Err(Unusable),
            value => Ok(value),
        }
    }

    fn fill(&self, typed: &Typed) -> Result<Option<String>, Unusable> {
        let (text, fixed, asked) = match &self.filling {
            Filling::Typed(field) => {
                let value = typed_in(typed, field);
                return match value.as_deref().is_none_or(safe) {
                    true => Ok(value),
                    false => Err(Unusable),
                };
            }
            Filling::Template { text, fixed, asked } => (text, fixed, asked),
        };
        let mut out = String::new();
        for piece in pieces(text) {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Name(name) => {
                    let field = asked.iter().find(|(known, _)| known == name).map(|(_, field)| field);
                    match fixed.get(name).cloned().or_else(|| typed_in(typed, field?)) {
                        Some(value) => out.push_str(&value),
                        None => return Ok(None),
                    }
                }
            }
        }
        match safe(&out) && !out.contains(['{', '}']) {
            true => Ok(Some(out)),
            false => Err(Unusable),
        }
    }

    fn fields(&self) -> Vec<Field> {
        match &self.filling {
            Filling::Typed(field) => vec![field.clone()],
            Filling::Template { asked, .. } => asked.iter().map(|(_, field)| field.clone()).collect(),
        }
    }
}

enum Piece<'a> {
    Text(&'a str),
    Name(&'a str),
}

/// `text` cut at its `{name}` placeholders.
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let named =
        |name: &str| !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch));
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let inside = &rest[open + 1..];
        let name = inside
            .find('}')
            .map(|close| &inside[..close])
            .filter(|name| named(name));
        let end = match name {
            Some(name) => {
                pieces.extend([Piece::Text(&rest[..open]), Piece::Name(name)]);
                open + name.len() + 2
            }
            None => {
                pieces.push(Piece::Text(&rest[..open + 1]));
                open + 1
            }
        };
        rest = &rest[end..];
    }
    pieces.push(Piece::Text(rest));
    pieces
}

/// `text` with its placeholders: those `about.variables` give are filled, and the rest are asked for.
fn template(text: &str, about: &Input, (key, name): (&str, &str)) -> Option<Part> {
    if !safe(text) {
        return None;
    }
    let mut fixed = HashMap::new();
    let mut asked: Vec<(String, Field)> = Vec::new();
    for piece in pieces(text) {
        let Piece::Name(placeholder) = piece else { continue };
        if fixed.contains_key(placeholder) || asked.iter().any(|(known, _)| known == placeholder) {
            continue;
        }
        let variable = about.variables.get(placeholder);
        let given = variable.and_then(|variable| variable.value.clone());
        if let Some(given) = given.filter(|given| !given.contains(['{', '}'])) {
            fixed.insert(placeholder.to_string(), given);
            continue;
        }
        let field = Field {
            key: format!("{key}:{placeholder}"),
            label: placeholder.to_string(),
            description: variable.and_then(Input::about).or_else(|| about.about()),
            secret: variable.map_or(about.is_secret, |variable| variable.is_secret || about.is_secret),
            required: about.is_required || variable.is_some_and(|variable| variable.is_required),
            default: variable.and_then(|variable| variable.default.clone()),
        };
        asked.push((placeholder.to_string(), field));
    }
    Some(Part {
        name: name.to_string(),
        required: about.is_required,
        filling: Filling::Template {
            text: text.to_string(),
            fixed,
            asked,
        },
    })
}

/// What `input` gives, with its placeholders, or else a box to type it in.
fn part(input: &Input, key: &str, name: &str) -> Option<Part> {
    if let Some(given) = input.value.as_ref().or(input.default.as_ref()) {
        return template(given, input, (key, name));
    }
    let field = Field {
        key: key.to_string(),
        label: name.to_string(),
        description: input.about(),
        secret: input.is_secret,
        required: input.is_required,
        default: None,
    };
    Some(Part {
        name: name.to_string(),
        required: input.is_required,
        filling: Filling::Typed(field),
    })
}

fn named(inputs: &[Named], key: &str, valid: fn(&str) -> bool) -> Option<Vec<Part>> {
    let part = |named: &Named| {
        let part = part(&named.input, &format!("{key}:{}", named.name), &named.name);
        part.filter(|part| valid(&part.name))
    };
    inputs.iter().map(part).collect()
}

fn fields<'a>(parts: impl Iterator<Item = &'a Part>) -> Vec<Field> {
    let mut seen = HashSet::new();
    let fields = parts.flat_map(Part::fields);
    fields.filter(|field| seen.insert(field.key.clone())).collect()
}

fn remote(remote: &Remote) -> Option<InstallOption> {
    let about = Input {
        is_required: true,
        variables: remote.variables.clone(),
        ..Input::default()
    };
    let url = template(&remote.url, &about, ("url", "url"))?;
    let headers = named(&remote.headers, "header", header_name)?;
    Some(InstallOption {
        kind: InstallKind::Remote,
        detail: match remote.kind {
            RemoteKind::StreamableHttp => "streamable-http".into(),
            RemoteKind::Sse => "sse".into(),
        },
        fields: fields([&url].into_iter().chain(&headers)),
        recipe: Recipe::Remote {
            kind: remote.kind,
            url,
            headers,
        },
    })
}

fn arguments(arguments: &[Argument], key: &str) -> Option<Vec<Word>> {
    let mut words = Vec::new();
    for (at, argument) in arguments.iter().enumerate() {
        let is_named = argument.kind == ArgumentKind::Named;
        if argument.is_repeated || (is_named && !flag(&argument.name)) {
            return None;
        }
        let flag = if is_named { argument.name.clone() } else { String::new() };
        let input = &argument.input;
        let valueless = input.value.is_none() && input.default.is_none() && input.variables.is_empty();
        // A flag with nothing to put after it is given when the entry requires it.
        if is_named && valueless {
            if input.is_required {
                words.push(Word { flag, part: None });
            }
            continue;
        }
        let label = [&argument.name, &argument.value_hint]
            .into_iter()
            .find(|name| !name.is_empty());
        let label = label.cloned().unwrap_or_else(|| format!("argument {}", at + 1));
        let part = part(input, &format!("{key}:{at}"), &label)?;
        words.push(Word { flag, part: Some(part) });
    }
    Some(words)
}

fn package(package: &Package, at: usize) -> Option<InstallOption> {
    let (kind, command) = match package.registry_type.as_str() {
        "npm" => (InstallKind::Npm, "npx"),
        "pypi" => (InstallKind::Pypi, "uvx"),
        "oci" => (InstallKind::Docker, "docker"),
        _ => return None,
    };
    let hinted = package.runtime_hint.is_empty() || package.runtime_hint == command;
    if package.transport.kind != "stdio" || !hinted {
        return None;
    }
    let (reference, detail) = reference(kind, &package.identifier, &package.version)?;
    let before = arguments(&package.runtime_arguments, &format!("runtime:{at}"))?;
    let after = arguments(&package.package_arguments, &format!("package:{at}"))?;
    let environment = named(&package.environment_variables, "env", environment_name)?;
    let of = |words: &[Word]| words.iter().filter_map(|word| word.part.clone()).collect::<Vec<_>>();
    let (first, last) = (of(&before), of(&after));
    Some(InstallOption {
        kind,
        detail,
        fields: fields(first.iter().chain(&environment).chain(&last)),
        recipe: Recipe::Package {
            reference,
            before,
            after,
            environment,
        },
    })
}

/// What the runtime is asked for, and its version.
fn reference(kind: InstallKind, name: &str, version: &str) -> Option<(String, String)> {
    let latest = || "latest".to_string();
    match kind {
        InstallKind::Npm if npm_name(name) => {
            let version = if exact(version) { version.to_string() } else { latest() };
            Some((format!("{name}@{version}"), version))
        }
        InstallKind::Pypi if pypi_name(name) => Some(match released(version) {
            true => (format!("{name}=={version}"), version.to_string()),
            false => (name.to_string(), latest()),
        }),
        InstallKind::Docker => {
            let tag = image_tag(name)?;
            Some((
                name.to_string(),
                if tag.is_empty() { latest() } else { tag.to_string() },
            ))
        }
        _ => None,
    }
}

fn safe(value: &str) -> bool {
    value.len() <= 16 * 1024 && !value.contains(['\0', '\r', '\n'])
}

fn safe_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https" && url.host_str().is_some() && url.username().is_empty() && url.password().is_none()
    })
}

/// Whether `text` starts with one of letters and digits and goes on with those and `marks`.
fn plain(text: &str, marks: &str) -> bool {
    text.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && text.chars().all(|ch| ch.is_ascii_alphanumeric() || marks.contains(ch))
}

fn header_name(name: &str) -> bool {
    let token = |ch: char| ch.is_ascii_alphanumeric() || "!#$%&'*+.^_`|~-".contains(ch);
    (1..=256).contains(&name.len()) && name.chars().all(token)
}

fn environment_name(name: &str) -> bool {
    let word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    (1..=256).contains(&name.len()) && name.chars().all(word) && !name.starts_with(|ch: char| ch.is_ascii_digit())
}

fn flag(name: &str) -> bool {
    let dashes = name.len() - name.trim_start_matches('-').len();
    (1..=2).contains(&dashes) && plain(&name[dashes..], "._-")
}

fn npm_name(name: &str) -> bool {
    let part = |part: &str| plain(part, "._~-") && !part.contains(|ch: char| ch.is_ascii_uppercase());
    let parts = name.strip_prefix('@').map_or(Some((None, name)), |scoped| {
        scoped.split_once('/').map(|(scope, name)| (Some(scope), name))
    });
    name.len() <= 214 && parts.is_some_and(|(scope, name)| scope.is_none_or(part) && part(name))
}

fn pypi_name(name: &str) -> bool {
    name.len() <= 200 && plain(name, "._-") && name.ends_with(|ch: char| ch.is_ascii_alphanumeric())
}

/// An image's tag, empty when it has none; none when it is not an image's name.
fn image_tag(image: &str) -> Option<&str> {
    let (image, digest) = image
        .split_once('@')
        .map_or((image, None), |(image, digest)| (image, Some(digest)));
    let hash = |digest: &str| {
        let hash = digest.strip_prefix("sha256:");
        hash.is_some_and(|hash| hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit()))
    };
    let (path, tag) = image.split_once(':').unwrap_or((image, ""));
    let named = plain(path, "._/-") && !path.contains(|ch: char| ch.is_ascii_uppercase());
    let tagged = tag.is_empty() || tag.chars().all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch));
    (image.len() <= 300 && named && tagged && !image.ends_with(':') && digest.is_none_or(hash)).then_some(tag)
}

/// Whether npm would take `version` as one release rather than a range or a tag.
fn exact(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let number = |part: &str| {
        !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()) && (part == "0" || !part.starts_with('0'))
    };
    core.split('.').count() == 3
        && core.split('.').all(number)
        && plain(version, ".-+")
        && !version.ends_with(['-', '+', '.'])
}

/// Whether `version` is a Python release: numbers, with only the words that mark a kind of release among them.
fn released(version: &str) -> bool {
    let public = version.split('+').next().unwrap_or_default().to_ascii_lowercase();
    let mut words = public
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .filter(|word| !word.is_empty());
    public.starts_with(|ch: char| ch.is_ascii_digit())
        && plain(version, "._-+!")
        && !version.ends_with(['.', '-', '_', '+', '!'])
        && words.all(|word| matches!(word, "a" | "b" | "rc" | "post" | "rev" | "r" | "dev"))
}
