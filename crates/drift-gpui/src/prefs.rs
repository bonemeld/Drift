//! What this device remembers between runs: the model, agent and level last chosen, and how the sidebar was left.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use drift_types::session::ModelRef;
use drift_types::turn::present;
use drift_types::voice::LOCAL;
use serde::{Deserialize, Serialize};

use crate::alerts::Kind;
use crate::design::syntax::Syntax;
use crate::host::files;

const FILE: &str = "ui.json";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub model: Option<ModelRef>,
    pub agent: Option<String>,
    /// The reasoning level by name: absent when never chosen, null for the model's own default.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub variant: Option<Option<String>>,
    /// The base the window is drawn in, by id.
    pub theme: Option<String>,
    /// The language Drift speaks, by id; none is English.
    pub language: Option<String>,
    /// Newer versions are not looked for.
    pub updates_off: bool,
    /// The conversation open last, and the workspace it or a new one was in, which Drift opens on.
    pub session: Option<String>,
    pub workspace: Option<String>,
    /// Workspaces whose conversations are folded away in the sidebar.
    pub collapsed: BTreeSet<String>,
    /// The workspaces' order from when each device kept its own, until the engine has it.
    pub order: Vec<String>,
    /// Where the window was last.
    pub window: Option<crate::placement::Placement>,
    /// The sidebar is out of the way.
    pub sidebar_hidden: bool,
    /// The sidebar's width in points, once the user has dragged its edge.
    pub sidebar_width: Option<f32>,
    /// The review panel's width in points, once the user has dragged its edge.
    pub review_width: Option<f32>,
    /// The browser pane's width in points, once the user has dragged its edge.
    pub browser_width: Option<f32>,
    /// The debug dock's width in points, once the user has dragged its edge.
    pub debug_width: Option<f32>,
    /// Day headings between each workspace's conversations.
    pub day_dividers: bool,
    /// Replies show what the model reasoned, folded.
    pub show_reasoning: bool,
    /// Models the user turned on in the model manager, by `provider/model`.
    pub shown_models: Vec<String>,
    /// Models the user turned off.
    pub hidden_models: Vec<String>,
    /// Providers in the order the user dragged them into in the model manager.
    pub provider_order: Vec<String>,
    /// Shortcuts the user changed, by action; none is a shortcut taken away.
    pub keybinds: crate::keybinds::Overrides,
    /// How the transcript shows calls, summaries and edited files, and which files preview.
    pub look: Look,
    /// The cards over the composer that show.
    pub cards: Cards,
    /// The accent by name or `#rrggbb`; none is the base's own.
    pub accent: Option<String>,
    /// The colours of the custom base.
    pub custom_theme: crate::design::color::Custom,
    /// The picture behind the conversation.
    pub backdrop: crate::backdrop::Backdrop,
    /// The faces the user chose for the interface and for code; none is the default.
    pub ui_font: Option<String>,
    pub code_font: Option<String>,
    /// How code and diffs are set: size, tabs, wrapping and how changed lines are marked.
    pub code: Code,
    /// How large everything is, and how round.
    pub sizes: crate::design::Sizes,
    /// What shows while Drift opens, and how its mascot swims.
    pub splash: crate::splash::Splash,
    /// Which alerts reach the desktop and what each plays.
    pub alerts: Alerts,
    /// Dictation and replies read aloud.
    pub voice: Voice,
    /// The logos of installed MCP servers, by name, as the registry they came from gives them.
    pub mcp_logos: BTreeMap<String, String>,
    /// The prompts sent, newest first, which Up in an empty composer brings back.
    pub sent: Vec<crate::drafts::Sent>,
    #[serde(skip)]
    path: PathBuf,
}

/// The cards over the composer the user may hide: the todo list, background work, and undone prompts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cards {
    pub todos: bool,
    pub tasks: bool,
    pub revert: bool,
    /// Each card stands on its own, rather than tucked behind the one below it.
    pub separate: bool,
}

impl Default for Cards {
    fn default() -> Self {
        Self {
            todos: true,
            tasks: true,
            revert: true,
            separate: false,
        }
    }
}

/// How speech becomes text and replies become speech; both off until turned on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Voice {
    /// The composer has a microphone button.
    pub dictation: bool,
    /// The microphone by its id; none is the system's own choice.
    pub microphone: Option<String>,
    /// Who transcribes: this computer, or a provider by id.
    pub provider: String,
    /// The speech model this computer uses.
    pub model: String,
    /// The language spoken, or `auto`.
    pub language: String,
    /// Words to expect.
    pub keyterms: Vec<String>,
    /// Finished replies have a button that reads them.
    pub read_aloud: bool,
    /// Every reply is read as it finishes.
    pub read_all: bool,
    /// Who speaks: this computer, or a provider by id.
    pub speech: String,
    /// The voice chosen for each of those; one missing is that provider's default.
    pub voices: BTreeMap<String, String>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            dictation: false,
            microphone: None,
            provider: LOCAL.into(),
            model: "large-v3-turbo-q5_0".into(),
            language: "en".into(),
            keyterms: Vec::new(),
            read_aloud: false,
            read_all: false,
            speech: LOCAL.into(),
            voices: BTreeMap::new(),
        }
    }
}

/// The figure a turn at work is marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Figure {
    #[default]
    Orbs,
    Float,
    Dots,
    Pulse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tint {
    #[default]
    Neutral,
    Accent,
    /// Slowly through every hue.
    Spectrum,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pace {
    Slow,
    #[default]
    Normal,
    Fast,
}

/// How a turn at work shows in the transcript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thinking {
    pub figure: Figure,
    pub tint: Tint,
    pub speed: Pace,
    /// Text follows the figure.
    pub label: bool,
    /// Light sweeps across that text.
    pub shimmer: bool,
    /// The user's own text; empty is the word Thinking.
    pub text: String,
}

impl Default for Thinking {
    fn default() -> Self {
        Self {
            figure: Figure::default(),
            tint: Tint::default(),
            speed: Pace::default(),
            label: false,
            shimmer: true,
            text: String::new(),
        }
    }
}

/// How a command's row shows its output: always folded, open only while it runs, or always open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandRows {
    #[default]
    Collapsed,
    Running,
    Open,
}

/// One kind of alert: whether it reaches the desktop, and the sound it plays, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Alert {
    pub notify: bool,
    pub sound: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Alerts {
    agent: Alert,
    permissions: Alert,
    errors: Alert,
    /// The user's own sound, by its file's name in the sounds folder.
    pub custom: Option<String>,
}

impl Alerts {
    pub fn of(&self, kind: Kind) -> &Alert {
        match kind {
            Kind::Agent => &self.agent,
            Kind::Permissions => &self.permissions,
            Kind::Errors => &self.errors,
        }
    }

    pub fn of_mut(&mut self, kind: Kind) -> &mut Alert {
        match kind {
            Kind::Agent => &mut self.agent,
            Kind::Permissions => &mut self.permissions,
            Kind::Errors => &mut self.errors,
        }
    }
}

/// How a diff marks an added or removed line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Indicator {
    Symbols,
    Bars,
    #[default]
    Background,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Code {
    pub font_size: u8,
    pub tab_width: u8,
    pub word_wrap: bool,
    pub diff_word_wrap: bool,
    pub diff_line_numbers: bool,
    pub diff_indicator: Indicator,
    pub syntax: Syntax,
}

impl Code {
    pub const DEFAULT: Self = Self {
        font_size: 13,
        tab_width: 4,
        word_wrap: false,
        diff_word_wrap: false,
        diff_line_numbers: true,
        diff_indicator: Indicator::Background,
        syntax: Syntax::Automatic,
    };
    pub const SIZES: [u8; 6] = [11, 12, 13, 14, 15, 16];
    pub const TABS: [u8; 3] = [2, 4, 8];

    /// The size code is set in, within the sizes offered.
    pub fn size(&self) -> f32 {
        f32::from(self.font_size.clamp(Self::SIZES[0], Self::SIZES[5]))
    }

    /// `text` with each tab as the spaces it is shown as.
    pub fn untab(&self, text: &str) -> String {
        text.replace('\t', &" ".repeat(usize::from(self.tab_width.clamp(1, 8))))
    }
}

impl Default for Code {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Which files a link opens in a preview: every kind with one, none, or those the user picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewMode {
    #[default]
    All,
    None,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    pub command_rows: CommandRows,
    /// Kinds of consecutive calls that fold into one row, by their keys.
    pub grouped: Vec<String>,
    /// A failed call's row starts open.
    pub errors_open: bool,
    /// A turn ends with the card of the files it edited.
    pub edited_files: bool,
    /// Compaction summaries fold behind their line, and start folded.
    pub summaries_fold: bool,
    pub summaries_folded: bool,
    pub previews: PreviewMode,
    /// The kinds a custom preview mode leaves to the editor, by their keys.
    pub unpreviewed: Vec<String>,
    /// Words fade in as a reply is written, about this many characters a second.
    pub reveal: bool,
    pub reveal_speed: u32,
    pub thinking: Thinking,
    /// A turn that only waits on background work shows an hourglass.
    pub waiting: bool,
}

impl Look {
    /// Whether files of `kind` are previewed, as the user set.
    pub fn shows(&self, kind: crate::preview::Kind) -> bool {
        match self.previews {
            PreviewMode::All => true,
            PreviewMode::None => false,
            PreviewMode::Custom => !self.unpreviewed.iter().any(|key| key == kind.key()),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Self {
            command_rows: CommandRows::default(),
            grouped: ["commands", "fetches", "mcp", "other"].map(String::from).to_vec(),
            errors_open: false,
            edited_files: true,
            summaries_fold: true,
            summaries_folded: true,
            previews: PreviewMode::default(),
            unpreviewed: Vec::new(),
            reveal: true,
            reveal_speed: 300,
            thinking: Thinking::default(),
            waiting: true,
        }
    }
}

impl Prefs {
    /// What `data_dir` holds, for the Drift of a linked `computer` or this one's; a file that is missing or cannot be
    /// read starts afresh.
    pub fn load(data_dir: &Path, computer: Option<&str>) -> Self {
        let path = data_dir.join(match computer {
            Some(id) => format!("ui-{}.json", id.chars().take(16).collect::<String>()),
            None => FILE.to_string(),
        });
        let saved = files::kept(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        Self {
            path,
            ..saved.unwrap_or_default()
        }
    }

    /// This version has kept preferences in `data_dir` before.
    pub fn saved_in(data_dir: &Path) -> bool {
        data_dir.join(FILE).exists()
    }

    /// Takes `other`'s preferences for its own, and stays in the file it is in.
    pub fn replace(&mut self, other: Self) {
        let path = std::mem::take(&mut self.path);
        *self = Self { path, ..other };
    }

    /// Takes everything of `other`'s but what is about one computer's own conversations, workspaces and models.
    pub fn share(&mut self, other: &Self) {
        self.update(|prefs| {
            let own = std::mem::take(prefs);
            *prefs = Self {
                model: own.model,
                agent: own.agent,
                variant: own.variant,
                session: own.session,
                workspace: own.workspace,
                collapsed: own.collapsed,
                order: own.order,
                window: own.window,
                shown_models: own.shown_models,
                hidden_models: own.hidden_models,
                provider_order: own.provider_order,
                mcp_logos: own.mcp_logos,
                sent: own.sent,
                path: own.path,
                ..other.clone()
            };
        });
    }

    /// The folder the preferences are in, where what they name is kept too.
    pub fn folder(&self) -> PathBuf {
        self.path.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// The folder the user's own sounds are kept in, beside the preferences.
    pub fn sounds(&self) -> PathBuf {
        self.path.with_file_name("sounds")
    }

    /// The file of the user's own sound.
    pub fn own_sound(&self) -> Option<PathBuf> {
        self.alerts.custom.as_ref().map(|name| self.sounds().join(name))
    }

    /// Changes the preferences and writes them, whole, beside the old file before taking its place.
    pub fn update(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.clone();
        change(self);
        if *self == before {
            return;
        }
        let written = serde_json::to_vec_pretty(self)
            .map_err(|error| error.to_string())
            .and_then(|bytes| files::keep(&self.path, &bytes));
        if let Err(error) = written {
            eprintln!("drift: preferences not saved: {error}");
        }
    }
}
