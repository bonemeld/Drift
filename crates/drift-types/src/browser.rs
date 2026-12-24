//! A conversation's browser, what its pane sends and is sent, and a project's setup for it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BrowserKind)]
pub enum Kind {
    #[default]
    Chrome,
    Edge,
    Firefox,
    Camoufox,
    /// Edge's Internet Explorer mode, for sites that need Trident.
    Ie,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Chrome, Kind::Edge, Kind::Firefox, Kind::Camoufox, Kind::Ie];

    pub fn id(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
            Self::Camoufox => "camoufox",
            Self::Ie => "ie",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Firefox => "Firefox",
            Self::Camoufox => "Camoufox",
            Self::Ie => "IE mode",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == text)
    }
}

/// Whether a conversation's profile is its own or its workspace's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BrowserStorage)]
pub enum Storage {
    #[default]
    Isolated,
    Shared,
}

/// Headless, or a real window placed off-screen for sites that check how a page renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = BrowserWindow)]
pub enum Window {
    #[default]
    Hidden,
    Offscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BrowserState {
    Running,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSettings {
    pub enabled: bool,
    pub engine: Kind,
    pub storage: Storage,
    pub window: Window,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: Kind::Chrome,
            storage: Storage::Isolated,
            window: Window::Hidden,
        }
    }
}

/// An alert, confirm or prompt waiting on a page; nothing else runs on it until it is answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DialogRecord {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_prompt: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageRecord {
    pub id: String,
    pub url: String,
    pub title: String,
    pub active: bool,
    /// Opened by a page (a popup or a link to a new tab), not by the agent.
    pub popup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<DialogRecord>,
}

/// A conversation's browser as the pane and the API show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRecord {
    pub session_id: String,
    pub engine: Kind,
    pub storage: Storage,
    pub window: Window,
    pub state: BrowserState,
    pub started_at: i64,
    pub pages: Vec<PageRecord>,
}

/// Whether an engine can run here, and what it would take if not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub engine: Kind,
    pub available: bool,
    /// The program it runs, or for IE mode, IEDriverServer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Set by the user in Settings rather than found.
    pub custom: bool,
    /// What is missing, when it is not available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    /// Drift can download it.
    pub downloadable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<Download>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub done: u64,
    pub total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A mouse event from the pane, in the page's CSS pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MouseInput {
    /// `down`, `up`, `move` or `wheel`.
    pub event: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub button: Option<String>,
    #[serde(default)]
    pub click_count: Option<u32>,
    #[serde(default)]
    pub delta_x: Option<f64>,
    #[serde(default)]
    pub delta_y: Option<f64>,
    #[serde(default)]
    pub modifiers: u8,
    /// The buttons held, as `MouseEvent.buttons` has them (1 left, 2 right, 4 middle), so a move with one held drags.
    #[serde(default)]
    pub buttons: u8,
}

impl MouseInput {
    /// A left press, which may open a select's list.
    pub fn presses(&self) -> bool {
        self.event == "down" && self.button.as_deref().is_none_or(|button| button == "left")
    }

    /// Whether Control or Meta is held, so a wheel turn zooms rather than scrolls.
    pub fn is_shortcut(&self) -> bool {
        self.modifiers & SHORTCUT != 0
    }
}

/// A key event from the pane, as a browser's `KeyboardEvent` describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyInput {
    /// `down` or `up`.
    pub event: String,
    pub key: String,
    pub code: String,
    #[serde(default)]
    pub key_code: u32,
    #[serde(default)]
    pub modifiers: u8,
}

/// The DevTools Protocol's bits for Control and Meta.
const SHORTCUT: u8 = 2 | 4;

impl KeyInput {
    /// Whether Control or Meta is held, so the key is a shortcut rather than typing.
    pub fn is_shortcut(&self) -> bool {
        self.modifiers & SHORTCUT != 0
    }
}

/// `browser` in drift.json.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowserProject {
    /// The engine this project's pages need, over Settings.
    pub engine: Option<Kind>,
    /// Where the app lives; `open` with a path, or with no address, starts here.
    pub base_url: Option<String>,
    /// Address patterns (`*` matches anything) that choose an engine when the browser opens on one.
    pub engines: BTreeMap<Kind, Vec<String>>,
    pub storage: Option<Storage>,
    pub window: Option<Window>,
    /// Hosts the browser may sign in to with the user's Windows account (patterns such as `*.corp.local`).
    pub integrated_auth: Vec<String>,
    /// How to sign in to the app with `login`.
    pub login: Option<Login>,
    /// What the agent should know about the app: its layout, menus, frames, quirks.
    pub notes: Option<String>,
}

/// How `login` signs in. Values may hold `{user}`, `{password}` and `{domain}` from the named credential.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Login {
    /// The credential to sign in with, stored in Settings > Browser for this workspace.
    pub credential: String,
    /// An address that signs in by itself, relative to `baseUrl` or absolute.
    pub url: Option<String>,
    /// Where the sign-in form is, relative to `baseUrl` or absolute; the current page when left out.
    pub path: Option<String>,
    /// Form fields to fill: a selector (`#id`, `name`, or CSS) and its value.
    pub fields: BTreeMap<String, String>,
    /// The selector of the button that sends the form.
    pub submit: Option<String>,
}

/// A credential as Settings shows it: never its password.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    pub name: String,
    pub user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub domain: String,
    #[serde(default)]
    pub has_password: bool,
}

/// One picture of the active page.
pub struct Frame {
    pub page: String,
    /// The page's size in CSS pixels, which pane coordinates map onto.
    pub width: f64,
    pub height: f64,
    pub jpeg: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Header<'a> {
    page: std::borrow::Cow<'a, str>,
    width: f64,
    height: f64,
}

impl Frame {
    /// One binary message: a 4-byte little-endian header length, the JSON header, then the JPEG.
    pub fn encode(&self) -> Vec<u8> {
        let header = Header {
            page: self.page.as_str().into(),
            width: self.width,
            height: self.height,
        };
        let header = serde_json::to_vec(&header).expect("a frame header always serialises");
        let length = u32::try_from(header.len()).expect("a frame header is short");

        let mut message = Vec::with_capacity(4 + header.len() + self.jpeg.len());
        message.extend_from_slice(&length.to_le_bytes());
        message.extend_from_slice(&header);
        message.extend_from_slice(&self.jpeg);

        message
    }

    /// The picture a message of `encode`'s carries; `None` for anything else.
    pub fn decode(message: &[u8]) -> Option<Self> {
        let (length, rest) = message.split_first_chunk::<4>()?;
        let (header, jpeg) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let header: Header = serde_json::from_slice(header).ok()?;

        Some(Self {
            page: header.page.into_owned(),
            width: header.width,
            height: header.height,
            jpeg: jpeg.to_vec(),
        })
    }
}

/// What the pane sends on its view socket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ViewInput {
    #[serde(rename = "mouse")]
    Mouse(MouseInput),
    #[serde(rename = "key")]
    Key(KeyInput),
    /// Composed text (an input method, a dead key), typed into the focused element.
    #[serde(rename = "text")]
    Text { text: String },
    /// What the user pasted: a paste event the page sees with its text and files, then the text inserted.
    #[serde(rename = "paste")]
    Paste {
        text: String,
        #[serde(default)]
        files: Vec<PaneFile>,
    },
    /// Text or files dropped on the pane at a point of the page.
    #[serde(rename = "drop")]
    Drop {
        x: f64,
        y: f64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        files: Vec<PaneFile>,
    },
    #[serde(rename = "select")]
    Select { page: String },
    #[serde(rename = "close")]
    Close { page: String },
    #[serde(rename = "newPage")]
    NewPage {},
    /// An address to load in the active page, or `back`, `forward`, `reload`.
    #[serde(rename = "navigate")]
    Navigate { url: String },
    #[serde(rename = "dialog")]
    Dialog { accept: bool, text: Option<String> },
    /// The size in CSS pixels the pane shows the page at, so the page can be laid out to fill it.
    #[serde(rename = "fit")]
    Fit { width: f64, height: f64 },
}

/// A file the pane pasted or dropped, its bytes in base64.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PaneFile {
    pub name: String,
    #[serde(default)]
    pub mime: String,
    pub data: String,
}

/// What a browser view sends its pane.
pub enum ViewOut {
    Frame(Arc<Frame>),
    Notice(Notice),
}

/// What the engine tells a pane besides frames, as JSON text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Notice {
    /// The CSS cursor the page shows under the pane's pointer.
    Cursor { cursor: String },
    /// Text this pane's click or shortcut copied in the browser, for the pane to put on its user's clipboard.
    Copied { text: String },
}

/// One copy or cut, told apart from the last by its id.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Copied {
    pub id: f64,
    pub text: String,
}
