//! A server being added or changed: everything its config holds as text being typed, and the config it makes.

use std::collections::{BTreeMap, HashSet};

use drift_engine::mcp::view::{OAuthInput, OAuthView};
use drift_engine::mcp::{ServerConfigInput, ServerConfigView, ServerView};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Stdio,
    Http,
    Sse,
}

/// Which list of names and values.
#[derive(Clone, Copy, PartialEq)]
pub enum List {
    Environment,
    Headers,
}

/// The command or one of its arguments, numbered so its box stays its own when others go.
pub struct Word {
    pub id: u64,
    pub text: String,
}

pub struct Pair {
    pub id: u64,
    pub key: String,
    pub value: String,
    /// The engine holds a value under this name; left empty, it is kept.
    pub saved: bool,
    /// Its value is shown rather than masked.
    pub shown: bool,
}

pub struct Form {
    /// The name it was saved under; none for a new server.
    pub original: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub command: Vec<Word>,
    pub environment: Vec<Pair>,
    pub cwd: String,
    pub url: String,
    pub headers: Vec<Pair>,
    /// A pre-registered app, for a server that will not register Drift; an empty id means none.
    pub client_id: String,
    pub client_secret: String,
    pub secret_saved: bool,
    /// Space-separated, as OAuth writes them.
    pub scopes: String,
    /// Seconds; empty for no limit.
    pub timeout: String,
    /// Read-only agents may use the tools it marks read-only.
    pub trusted: bool,
    pub error: Option<String>,
    numbered: u64,
}

impl Form {
    pub fn new() -> Self {
        let mut form = Self {
            original: None,
            name: String::new(),
            kind: Kind::Stdio,
            command: Vec::new(),
            environment: Vec::new(),
            cwd: String::new(),
            url: String::new(),
            headers: Vec::new(),
            client_id: String::new(),
            client_secret: String::new(),
            secret_saved: false,
            scopes: String::new(),
            timeout: String::new(),
            trusted: true,
            error: None,
            numbered: 0,
        };
        form.add_word(String::new());
        form
    }

    pub fn of(server: &ServerView) -> Self {
        let mut form = Self::new();
        form.original = Some(server.name.clone());
        form.name = server.name.clone();
        form.trusted = server.read_only_trusted;
        let timeout = match &server.config {
            ServerConfigView::Stdio {
                command,
                args,
                env,
                cwd,
                timeout_seconds,
            } => {
                form.command[0].text = command.clone();
                args.iter().for_each(|arg| form.add_word(arg.clone()));
                env.iter().for_each(|name| form.add_pair(List::Environment, name));
                form.cwd = cwd.clone().unwrap_or_default();
                timeout_seconds
            }
            ServerConfigView::Http {
                url,
                headers,
                oauth,
                timeout_seconds,
            } => {
                form.remote(Kind::Http, url, headers, oauth.as_ref());
                timeout_seconds
            }
            ServerConfigView::Sse {
                url,
                headers,
                oauth,
                timeout_seconds,
            } => {
                form.remote(Kind::Sse, url, headers, oauth.as_ref());
                timeout_seconds
            }
        };
        form.timeout = timeout.map_or_else(String::new, |seconds| seconds.to_string());
        form
    }

    fn remote(&mut self, kind: Kind, url: &str, headers: &[String], app: Option<&OAuthView>) {
        self.kind = kind;
        self.url = url.to_string();
        headers.iter().for_each(|name| self.add_pair(List::Headers, name));
        if let Some(app) = app {
            self.client_id = app.client_id.clone();
            self.secret_saved = app.has_secret;
            self.scopes = app.scopes.join(" ");
        }
    }

    fn next(&mut self) -> u64 {
        self.numbered += 1;
        self.numbered
    }

    pub fn add_word(&mut self, text: String) {
        let id = self.next();
        self.command.push(Word { id, text });
    }

    /// Adds an entry; one with a name already is the engine's, with a value it holds.
    pub fn add_pair(&mut self, list: List, saved: &str) {
        let pair = Pair {
            id: self.next(),
            key: saved.to_string(),
            value: String::new(),
            saved: !saved.is_empty(),
            shown: false,
        };
        self.pairs(list).push(pair);
    }

    pub fn pairs(&mut self, list: List) -> &mut Vec<Pair> {
        match list {
            List::Environment => &mut self.environment,
            List::Headers => &mut self.headers,
        }
    }

    pub fn pair(&mut self, list: List, id: u64) -> Option<&mut Pair> {
        self.pairs(list).iter_mut().find(|pair| pair.id == id)
    }

    /// A changed name is a new entry: the engine holds nothing under it to keep.
    pub fn name_pair(&mut self, list: List, id: u64, key: String) {
        if let Some(pair) = self.pair(list, id) {
            pair.saved = false;
            pair.key = key;
        }
    }

    /// A saved secret belongs to the client id it was saved with.
    pub fn set_client_id(&mut self, id: String) {
        self.secret_saved &= id.trim() == self.client_id.trim();
        self.client_id = id;
    }

    /// The name and config to save, or the string that says what is wrong.
    pub fn config(&self) -> Result<(String, ServerConfigInput), &'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("drift.mcp.nameRequired");
        }
        let allowed = |letter: char| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_';
        if name.len() > 128 || !name.chars().all(allowed) {
            return Err("drift.mcp.form.nameInvalid");
        }
        let timeout_seconds = match self.timeout.trim() {
            "" => None,
            typed => match typed.parse::<u64>() {
                Ok(seconds) if seconds > 0 => Some(seconds),
                _ => return Err("drift.mcp.form.timeoutInvalid"),
            },
        };
        let config = match self.kind {
            Kind::Stdio => self.local(timeout_seconds)?,
            Kind::Http | Kind::Sse => {
                let url = self.checked_url()?;
                let headers = values(&self.headers)?;
                let oauth = self.app();
                match self.kind {
                    Kind::Sse => ServerConfigInput::Sse {
                        url,
                        headers,
                        oauth,
                        timeout_seconds,
                    },
                    _ => ServerConfigInput::Http {
                        url,
                        headers,
                        oauth,
                        timeout_seconds,
                    },
                }
            }
        };
        Ok((name.to_string(), config))
    }

    fn local(&self, timeout_seconds: Option<u64>) -> Result<ServerConfigInput, &'static str> {
        let mut words = self.command.iter().map(|word| word.text.clone());
        let command = words
            .next()
            .filter(|command| !command.trim().is_empty())
            .ok_or("drift.mcp.form.commandRequired")?;
        let cwd = self.cwd.trim();
        Ok(ServerConfigInput::Stdio {
            command,
            args: words.collect(),
            env: values(&self.environment)?,
            cwd: (!cwd.is_empty()).then(|| cwd.to_string()),
            timeout_seconds,
        })
    }

    fn checked_url(&self) -> Result<String, &'static str> {
        let url = self.url.trim();
        if url.is_empty() {
            return Err("drift.mcp.form.urlRequired");
        }
        let host = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
        match host {
            Some(host) if host.starts_with(|first: char| first.is_alphanumeric() || first == '[') => {
                Ok(url.to_string())
            }
            _ => Err("drift.mcp.form.urlInvalid"),
        }
    }

    fn app(&self) -> Option<OAuthInput> {
        let client_id = self.client_id.trim();
        (!client_id.is_empty()).then(|| OAuthInput {
            client_id: client_id.to_string(),
            client_secret: (!self.client_secret.is_empty()).then(|| self.client_secret.clone()),
            scopes: self.scopes.split_whitespace().map(str::to_string).collect(),
        })
    }
}

/// The entries by name, a saved one left empty as none, which keeps its value.
fn values(pairs: &[Pair]) -> Result<BTreeMap<String, Option<String>>, &'static str> {
    let filled = || {
        pairs
            .iter()
            .filter(|pair| pair.saved || !pair.key.is_empty() || !pair.value.is_empty())
    };
    let mut names = HashSet::new();
    if filled().any(|pair| pair.key.is_empty() || !names.insert(&pair.key)) {
        return Err("drift.mcp.form.pairInvalid");
    }
    let kept = |pair: &Pair| pair.saved && pair.value.is_empty();
    Ok(filled()
        .map(|pair| (pair.key.clone(), (!kept(pair)).then(|| pair.value.clone())))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> ServerView {
        ServerView {
            name: "files".into(),
            config: ServerConfigView::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "server".into()],
                env: vec!["TOKEN".into()],
                cwd: None,
                timeout_seconds: Some(30),
            },
            enabled: true,
            read_only_trusted: false,
            updated_at: 0,
            workspaces: Vec::new(),
            bundle: None,
        }
    }

    #[test]
    fn a_saved_server_goes_back_as_it_was_with_its_secrets_kept() {
        let (name, config) = Form::of(&saved()).config().unwrap();
        assert_eq!(name, "files");
        assert_eq!(
            config,
            ServerConfigInput::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "server".into()],
                env: BTreeMap::from([("TOKEN".into(), None)]),
                cwd: None,
                timeout_seconds: Some(30),
            }
        );
    }

    #[test]
    fn a_renamed_entry_no_longer_keeps_the_value_saved_under_its_old_name() {
        let mut form = Form::of(&saved());
        let id = form.environment[0].id;
        form.name_pair(List::Environment, id, "KEY".into());
        let Ok((_, ServerConfigInput::Stdio { env, .. })) = form.config() else {
            panic!("the form is complete");
        };
        assert_eq!(env, BTreeMap::from([("KEY".into(), Some(String::new()))]));
    }

    #[test]
    fn a_form_says_what_is_missing_or_wrong() {
        let mut form = Form::new();
        assert_eq!(form.config(), Err("drift.mcp.nameRequired"));
        form.name = "my server".into();
        assert_eq!(form.config(), Err("drift.mcp.form.nameInvalid"));
        form.name = "server".into();
        assert_eq!(form.config(), Err("drift.mcp.form.commandRequired"));
        form.kind = Kind::Http;
        assert_eq!(form.config(), Err("drift.mcp.form.urlRequired"));
        form.url = "ftp://host".into();
        assert_eq!(form.config(), Err("drift.mcp.form.urlInvalid"));
        form.url = "https://host/mcp".into();
        form.add_pair(List::Headers, "");
        form.headers[0].value = "no name".into();
        assert_eq!(form.config(), Err("drift.mcp.form.pairInvalid"));
        form.headers.clear();
        form.timeout = "0".into();
        assert_eq!(form.config(), Err("drift.mcp.form.timeoutInvalid"));
        form.timeout.clear();
        assert!(form.config().is_ok());
    }
}
