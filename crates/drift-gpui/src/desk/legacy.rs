//! What the 2.6 line kept, read once by the first 3.0 to open its data: its interface settings, which are only in the
//! web view's own storage, and the few its shell kept beside the conversations. All of it is left where it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use drift_engine::Engine;
use rusqlite::{Connection, OpenFlags};
use rusty_leveldb::{DB, LdbIterator as _, Options};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::alerts::Kind;
use crate::design::{Corners, ICONS, TEXT, ZOOM, settled};
use crate::prefs::Prefs;
use crate::sound;

/// Where the web view keeps its pages' storage, under the app's local folder.
const STORAGE: &str = "EBWebView/Default/Local Storage/leveldb";
/// Before each of the interface's keys there: its page's address, then how the key itself is written.
const PAGE: &[u8] = b"_http://tauri.localhost\0\x01";
/// The bases saved under names of their own before 2.4.0, and the base and accent each became.
const RENAMED: [(&str, &str, &str); 5] = [
    ("drift-dark", "drift-charcoal", ""),
    ("drift-default", "drift-charcoal", ""),
    ("drift-graphite", "drift-charcoal", "silver"),
    ("drift-slate", "drift-midnight", "teal"),
    ("drift-aubergine", "drift-plum", ""),
];

/// Its values by key, each still as it was written.
#[derive(Default)]
struct Kept(HashMap<String, Value>);

impl Kept {
    /// The value under `key` when it has the shape asked for; one bad value loses only itself.
    fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        shaped(self.0.get(key)?)
    }

    fn put<T: DeserializeOwned>(&self, key: &str, place: &mut T) {
        if let Some(value) = self.get(key) {
            *place = value;
        }
    }

    fn part<T: DeserializeOwned>(&self, key: &str, name: &str, place: &mut T) {
        if let Some(value) = self.0.get(key).and_then(|whole| shaped(whole.get(name)?)) {
            *place = value;
        }
    }

    /// Text that says something; the web kept an empty string for none.
    fn text(&self, key: &str) -> Option<String> {
        self.get(key).filter(|text: &String| !text.is_empty())
    }

    /// The names a map holds as `on`.
    fn named(&self, key: &str, on: bool) -> Vec<String> {
        let map: HashMap<String, bool> = self.get(key).unwrap_or_default();
        let mut names: Vec<String> = map
            .into_iter()
            .filter(|(_, value)| *value == on)
            .map(|(name, _)| name)
            .collect();
        names.sort();
        names
    }
}

fn shaped<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// Its interface settings as this version keeps them.
fn prefs(kept: &Kept) -> Prefs {
    let mut prefs = Prefs::default();
    prefs.model = kept.get("drift.model");
    prefs.agent = kept.text("drift.agent");
    prefs.variant = kept.0.get("drift.variant").map(shaped);
    prefs.session = kept.text("drift.session");
    prefs.workspace = kept.text("drift.workspace");
    kept.put("drift.workspace.order", &mut prefs.order);
    kept.put("drift.workspace.collapsed", &mut prefs.collapsed);
    prefs.language = kept.text("drift.language");
    prefs.updates_off = kept.get("drift.autoUpdate") == Some(false);
    kept.put("drift.sidebar.hidden", &mut prefs.sidebar_hidden);
    kept.put("drift.sidebar.width", &mut prefs.sidebar_width);
    kept.put("drift.review.width", &mut prefs.review_width);
    kept.put("drift.browser.width", &mut prefs.browser_width);
    kept.put("drift.debug.width", &mut prefs.debug_width);
    kept.put("drift.sidebar.dayDividers", &mut prefs.day_dividers);
    kept.put("drift.reasoning", &mut prefs.show_reasoning);
    kept.put("drift.models.shown", &mut prefs.shown_models);
    kept.put("drift.models.hidden", &mut prefs.hidden_models);
    kept.put("drift.models.providerOrder", &mut prefs.provider_order);
    kept.put("drift.keybinds", &mut prefs.keybinds);
    kept.put("drift.mcp.logos", &mut prefs.mcp_logos);
    kept.put("drift.composer.history", &mut prefs.sent);
    kept.part("drift.composer.cards", "todos", &mut prefs.cards.todos);
    kept.part("drift.composer.cards", "tasks", &mut prefs.cards.tasks);
    kept.part("drift.composer.cards", "revert", &mut prefs.cards.revert);
    prefs.cards.separate = kept.text("drift.composer.cardStyle").as_deref() == Some("separate");
    theme(kept, &mut prefs);
    sizes(kept, &mut prefs);
    look(kept, &mut prefs);
    alerts(kept, &mut prefs);
    voice(kept, &mut prefs);
    prefs
}

fn theme(kept: &Kept, prefs: &mut Prefs) {
    let accent = kept.text("drift.theme.accent");
    let base = kept.text("drift.theme");
    let renamed = RENAMED.iter().find(|(old, ..)| Some(*old) == base.as_deref());
    (prefs.theme, prefs.accent) = match renamed {
        Some((_, now, implied)) => (
            Some((*now).into()),
            accent.or_else(|| (!implied.is_empty()).then(|| (*implied).into())),
        ),
        None => (base, accent),
    };
    prefs.ui_font = kept.text("drift.theme.uiFont");
    prefs.code_font = kept.text("drift.theme.codeFont");
    kept.put("drift.theme.custom", &mut prefs.custom_theme);
    kept.put("drift.code.syntaxTheme", &mut prefs.code.syntax);
    kept.put("drift.backdrop.dim", &mut prefs.backdrop.dim);
    kept.put("drift.backdrop.blur", &mut prefs.backdrop.blur);
    kept.put("drift.splash.enabled", &mut prefs.splash.on);
    kept.put("drift.splash.mascot", &mut prefs.splash.mascot);
    kept.put("drift.splash.exit", &mut prefs.splash.exit);
    kept.put("drift.splash.duration", &mut prefs.splash.longest);
    kept.put("drift.splash.font", &mut prefs.splash.font);
    kept.put("drift.code.fontSize", &mut prefs.code.font_size);
    kept.put("drift.code.tabWidth", &mut prefs.code.tab_width);
    kept.put("drift.code.wordWrap", &mut prefs.code.word_wrap);
    kept.put("drift.code.diffWordWrap", &mut prefs.code.diff_word_wrap);
    kept.put("drift.code.diffLineNumbers", &mut prefs.code.diff_line_numbers);
    kept.put("drift.code.diffIndicator", &mut prefs.code.diff_indicator);
}

fn sizes(kept: &Kept, prefs: &mut Prefs) {
    let sizes = &mut prefs.sizes;
    for (key, size, range) in [
        ("drift.zoom", &mut sizes.zoom, ZOOM),
        ("drift.text.interface", &mut sizes.interface, TEXT),
        ("drift.text.conversation", &mut sizes.conversation, TEXT),
        ("drift.text.sidebar", &mut sizes.sidebar, TEXT),
        ("drift.text.composer", &mut sizes.composer, TEXT),
        ("drift.text.settings", &mut sizes.settings, TEXT),
        ("drift.icons.scale", &mut sizes.icons, ICONS),
    ] {
        kept.put(key, size);
        *size = settled(*size, range);
    }
    // The web keeps an empty string for the default corners.
    sizes.corners = kept.get("drift.theme.corners").unwrap_or(Corners::Default);
}

fn look(kept: &Kept, prefs: &mut Prefs) {
    let look = &mut prefs.look;
    kept.put("drift.transcript.collapseCommands", &mut look.command_rows);
    if kept.0.contains_key("drift.transcript.groups") {
        look.grouped = kept.named("drift.transcript.groups", true);
    }
    kept.put("drift.toolErrors.expanded", &mut look.errors_open);
    kept.put("drift.transcript.editedFiles", &mut look.edited_files);
    kept.put("drift.compaction.collapsible", &mut look.summaries_fold);
    kept.put("drift.compaction.collapsed", &mut look.summaries_folded);
    kept.part("drift.preview.prefs", "mode", &mut look.previews);
    let mut types: HashMap<String, bool> = HashMap::new();
    kept.part("drift.preview.prefs", "types", &mut types);
    look.unpreviewed = types.into_iter().filter(|(_, on)| !on).map(|(kind, _)| kind).collect();
    look.unpreviewed.sort();
    kept.put("drift.waiting.indicator", &mut look.waiting);
    kept.put("drift.responses.animate", &mut look.reveal);
    kept.put("drift.responses.speed", &mut look.reveal_speed);

    let thinking = &mut look.thinking;
    const THINKING: &str = "drift.thinking.indicator";
    kept.part(THINKING, "style", &mut thinking.figure);
    kept.part(THINKING, "tint", &mut thinking.tint);
    kept.part(THINKING, "speed", &mut thinking.speed);
    kept.part(THINKING, "label", &mut thinking.label);
    kept.part(THINKING, "shimmer", &mut thinking.shimmer);
    kept.part(THINKING, "text", &mut thinking.text);
}

fn alerts(kept: &Kept, prefs: &mut Prefs) {
    let all = kept.get("drift.notifications").unwrap_or(false);
    for (kind, name) in [
        (Kind::Agent, "agent"),
        (Kind::Permissions, "permission"),
        (Kind::Errors, "error"),
    ] {
        let alert = prefs.alerts.of_mut(kind);
        alert.notify = all;
        kept.part("drift.notifications.events", name, &mut alert.notify);
        kept.part("drift.notifications.sounds", name, &mut alert.sound);
        alert.sound = alert.sound.take().filter(|sound| sound != "none");
    }
}

fn voice(kept: &Kept, prefs: &mut Prefs) {
    let voice = &mut prefs.voice;
    // The microphone and this computer's voices had the web view's own names, which mean nothing outside it.
    kept.put("drift.voice.dictation.enabled", &mut voice.dictation);
    kept.put("drift.voice.dictation.provider", &mut voice.provider);
    kept.put("drift.voice.dictation.model", &mut voice.model);
    kept.put("drift.voice.dictation.language", &mut voice.language);
    kept.put("drift.voice.dictation.keyterms", &mut voice.keyterms);
    kept.put("drift.voice.readAloud.enabled", &mut voice.read_aloud);
    kept.put("drift.voice.readAloud.auto", &mut voice.read_all);
    kept.put("drift.voice.readAloud.provider", &mut voice.speech);
    kept.put("drift.voice.readAloud.voices", &mut voice.voices);
    voice.voices.remove(drift_types::voice::LOCAL);
}

/// Its background picture, kept inside its settings, as the file this version draws; whether there is one.
fn own_backdrop(kept: &Kept, folder: &Path) -> bool {
    kept.text("drift.backdrop.image")
        .and_then(|url| from_url(&url))
        .is_some_and(|picture| crate::backdrop::keep(&picture, folder).is_ok())
}

/// The bytes a `data:` URL holds.
fn from_url(url: &str) -> Option<Vec<u8>> {
    let (_, encoded) = url.split_once(";base64,")?;
    base64::engine::general_purpose::STANDARD.decode(encoded).ok()
}

/// Its own sound, kept inside its settings, as the file this version plays: the file's name.
fn own_sound(kept: &Kept, sounds: &Path) -> Option<String> {
    let mut url = String::new();
    kept.part("drift.notifications.customSound", "dataUrl", &mut url);
    let mut name = String::new();
    kept.part("drift.notifications.customSound", "name", &mut name);
    let name = Path::new(&name).file_name()?.to_str()?;
    sound::mime(Path::new(name))?;
    let bytes = from_url(&url)?;
    std::fs::create_dir_all(sounds).ok()?;
    std::fs::write(sounds.join(name), bytes).ok()?;
    Some(name.to_string())
}

/// A string as the web view's storage writes it: a byte that says how, then the text.
fn text(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, wide) => {
            let (units, _) = wide.as_chunks::<2>();
            String::from_utf16(&units.iter().map(|unit| u16::from_le_bytes(*unit)).collect::<Vec<_>>()).ok()
        }
        (1, narrow) => Some(narrow.iter().map(|byte| char::from(*byte)).collect()),
        _ => None,
    }
}

/// Every setting in the web view's storage at `folder`, read from a copy at `copy`, as opening it writes to it.
fn stored(folder: &Path, copy: &Path) -> Result<Kept, String> {
    let said = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(copy).map_err(said)?;
    for file in std::fs::read_dir(folder).map_err(said)?.flatten() {
        if file.file_name() != "LOCK" {
            std::fs::copy(file.path(), copy.join(file.file_name())).map_err(said)?;
        }
    }
    let options = Options {
        create_if_missing: false,
        ..Options::default()
    };
    let mut store = DB::open(copy, options).map_err(|error| error.to_string())?;
    let mut entries = store.new_iter().map_err(|error| error.to_string())?;
    let mut kept = Kept::default();
    while let Some((key, value)) = entries.next() {
        let Some(name) = key.strip_prefix(PAGE).and_then(|name| std::str::from_utf8(name).ok()) else {
            continue;
        };
        let value = text(&value).and_then(|value| serde_json::from_str(&value).ok());
        if let Some(value) = value {
            kept.0.insert(name.to_string(), value);
        }
    }
    Ok(kept)
}

/// What 2.6 left for the engine to keep from now on.
#[derive(Debug, Default, PartialEq)]
pub struct Left {
    /// In milliseconds, 0 for no limit.
    shell_timeout: Option<u64>,
    /// What the user changed on each agent, by name.
    agents: Vec<(String, Value)>,
}

impl Left {
    pub fn hand_over(self, engine: &std::sync::Arc<Engine>) {
        if let Some(limit) = self.shell_timeout
            && let Err(error) = engine.save_shell_timeout(limit)
        {
            eprintln!("drift: the shell limit was not carried over: {error}");
        }
        for (name, value) in self.agents {
            if let Err(error) = engine.save_agent_override(&name, Some(value)) {
                eprintln!("drift: the changes to agent {name} were not carried over: {error}");
            }
        }
    }
}

fn left(database: &Path) -> rusqlite::Result<Left> {
    let database = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let policy: Option<String> = database
        .query_row(
            "SELECT value FROM app_setting WHERE key = 'shell_timeout_policy'",
            [],
            |row| row.get(0),
        )
        .ok();
    let shell_timeout = policy
        .and_then(|policy| serde_json::from_str::<Value>(&policy).ok())
        .and_then(|policy| match policy.get("timeoutMs")? {
            Value::Null => Some(0),
            limit => limit.as_u64(),
        });
    let mut changed = database.prepare("SELECT key, value_json FROM prompt_override ORDER BY key")?;
    let agents = changed
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .filter_map(Result::ok)
        .filter_map(|(key, value)| {
            let name = key.strip_prefix("agent:")?.to_string();
            Some((name, serde_json::from_str(&value).ok()?))
        })
        .collect();
    Ok(Left { shell_timeout, agents })
}

/// Makes 2.6's settings this version's when `data_dir` was 2.6's and 3.0 has not opened it before; `web` is the app's
/// local folder. Whatever cannot be read starts at its default.
pub fn carry_over(data_dir: &Path, web: &Path) -> Left {
    let database = data_dir.join("drift.db");
    if Prefs::saved_in(data_dir) || !database.exists() {
        return Left::default();
    }
    let copy = std::env::temp_dir().join(format!("drift-settings-{}", std::process::id()));
    let kept = stored(&web.join(STORAGE), &copy).unwrap_or_else(|error| {
        eprintln!("drift: 2.6's settings could not be read: {error}");
        Kept::default()
    });
    std::fs::remove_dir_all(&copy).ok();

    let mut carried = prefs(&kept);
    let sounds = data_dir.join("sounds");
    carried.alerts.custom = own_sound(&kept, &sounds);
    carried.backdrop.on = own_backdrop(&kept, data_dir);
    Prefs::load(data_dir, None).update(|prefs| prefs.replace(carried));
    left(&database).unwrap_or_default()
}

/// The app's local folder, which its web view kept its files under.
pub fn web_folder(identity: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(identity))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::prefs::{CommandRows, Figure, PreviewMode};

    fn kept(values: Value) -> Kept {
        Kept(serde_json::from_value(values).unwrap())
    }

    #[test]
    fn its_settings_become_this_versions() {
        let prefs = prefs(&kept(json!({
            "drift.autoUpdate": false,
            "drift.theme": "drift-slate",
            "drift.theme.corners": "sharp",
            "drift.text.sidebar": 9,
            "drift.variant": null,
            "drift.model": { "provider": "anthropic", "model": "claude" },
            "drift.keybinds": { "palette": "ctrl+p", "settings": null },
            "drift.transcript.collapseCommands": "open",
            "drift.transcript.groups": { "commands": false, "edits": true },
            "drift.preview.prefs": { "mode": "custom", "types": { "pdf": false, "image": true } },
            "drift.thinking.indicator": { "style": "plugin:fish", "label": true, "shimmer": false },
            "drift.notifications": true,
            "drift.notifications.events": { "error": false },
            "drift.notifications.sounds": { "agent": "yup-01", "error": "none" },
            "drift.voice.readAloud.voices": { "local": "David", "openai": "cedar" },
            "drift.composer.history": [{ "text": "hello", "mentions": ["a.rs"] }],
        })));

        assert!(prefs.updates_off);
        assert_eq!(prefs.theme.as_deref(), Some("drift-midnight"));
        assert_eq!(prefs.accent.as_deref(), Some("teal"));
        assert_eq!(prefs.sizes.corners, Corners::Sharp);
        assert_eq!(prefs.sizes.sidebar, TEXT.1);
        assert_eq!(prefs.variant, Some(None));
        assert_eq!(prefs.keybinds["settings"], None);
        assert_eq!(prefs.look.command_rows, CommandRows::Open);
        assert_eq!(prefs.look.grouped, ["edits"]);
        assert_eq!(prefs.look.previews, PreviewMode::Custom);
        assert_eq!(prefs.look.unpreviewed, ["pdf"]);
        assert_eq!(prefs.look.thinking.figure, Figure::Orbs);
        assert!(prefs.look.thinking.label && !prefs.look.thinking.shimmer);
        assert!(prefs.alerts.of(Kind::Agent).notify && !prefs.alerts.of(Kind::Errors).notify);
        assert_eq!(prefs.alerts.of(Kind::Agent).sound.as_deref(), Some("yup-01"));
        assert_eq!(prefs.alerts.of(Kind::Errors).sound, None);
        assert_eq!(prefs.voice.voices.len(), 1);
        assert_eq!(prefs.sent[0].text, "hello");
    }

    #[test]
    fn nothing_kept_is_every_default() {
        assert!(prefs(&Kept::default()) == Prefs::default());
    }

    #[test]
    fn the_first_open_carries_everything_over_once() {
        let folder = std::env::temp_dir().join(format!("drift-legacy-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let storage = folder.join(STORAGE);
        std::fs::create_dir_all(&storage).unwrap();
        let entry = |name: &str| [PAGE, name.as_bytes()].concat();
        let wide: Vec<u8> = "\"Überschrift\"".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut web = DB::open(&storage, Options::default()).unwrap();
        web.put(&entry("drift.theme"), b"\x01\"drift-plum\"").unwrap();
        web.put(&entry("drift.theme.uiFont"), &[&[0], wide.as_slice()].concat())
            .unwrap();
        web.put(
            &entry("drift.notifications.customSound"),
            b"\x01{\"name\":\"ping.wav\",\"dataUrl\":\"data:audio/wav;base64,AQID\"}",
        )
        .unwrap();
        web.put(b"_http://localhost:1420\0\x01drift.theme", b"\x01\"drift-dim\"")
            .unwrap();
        web.close().unwrap();
        drop(web);

        let database = Connection::open(folder.join("drift.db")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE app_setting(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
                 CREATE TABLE prompt_override(key TEXT PRIMARY KEY, value_json TEXT NOT NULL) STRICT;
                 INSERT INTO app_setting VALUES('shell_timeout_policy', '{\"timeoutMs\":null}');
                 INSERT INTO prompt_override VALUES('agent:build', '{\"prompt\":\"Be brief\"}');",
            )
            .unwrap();
        drop(database);

        let left = carry_over(&folder, &folder);
        assert_eq!(left.shell_timeout, Some(0));
        assert_eq!(left.agents, [("build".to_string(), json!({ "prompt": "Be brief" }))]);
        let prefs = Prefs::load(&folder, None);
        assert_eq!(prefs.theme.as_deref(), Some("drift-plum"));
        assert_eq!(prefs.ui_font.as_deref(), Some("Überschrift"));
        assert_eq!(std::fs::read(prefs.own_sound().unwrap()).unwrap(), [1, 2, 3]);
        assert_eq!(carry_over(&folder, &folder), Left::default());
        std::fs::remove_dir_all(&folder).ok();
    }
}
