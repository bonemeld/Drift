//! Drift's window drawn with GPUI instead of a webview, on the engine linked in process: a prototype to judge a port.
//! `drift-gpui [--live] [--data-dir DIR] [--app-accounts] [--session ID] [--prompt TEXT] [--theme BASE] [--top | --at N] [--snapshot FILE.png [--wait SECONDS]]`

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// What only a desktop host calls stays beside what both do.
#![cfg_attr(target_family = "wasm", allow(dead_code))]

mod accept;
mod account;
mod alerts;
mod app;
mod archive;
mod arrange;
mod aside;
mod assets;
mod attach;
mod attention;
mod backdrop;
mod browser;
mod browser_keys;
mod caption;
mod caret;
mod choice;
mod clock;
mod comments;
mod composer;
mod computers;
mod debug;
mod design;
mod diff;
mod dock;
mod drafts;
mod drawer;
mod empty;
mod engine;
mod filetype;
mod find;
#[cfg(any(target_family = "wasm", test))]
mod finger;
mod folders;
mod highlight;
#[cfg(not(target_family = "wasm"))]
#[path = "desk/mod.rs"]
mod host;
#[cfg(target_family = "wasm")]
#[path = "web/mod.rs"]
mod host;
mod i18n;
mod jellyfish;
mod keybinds;
mod lightbox;
mod links;
mod logos;
mod mascot;
mod mention;
mod menus;
mod meter;
mod modal;
mod model_details;
mod models;
mod modes;
mod named;
mod nav;
mod page;
mod palette;
mod paths;
mod pdf;
mod phone;
mod picker;
mod placement;
mod prefs;
mod preview;
mod prose;
mod queue;
mod reorder;
mod review;
mod search;
mod send;
mod settings;
mod shared;
mod sidebar;
mod sidebar_keys;
mod slash;
mod sound;
mod splash;
mod spot;
mod stacked;
#[cfg(feature = "snapshot")]
mod stage;
mod startup;
mod thinking;
mod tools;
mod transcript;
mod usage;
mod viewer;
mod voice;
mod walk;
mod wheel;
#[cfg(windows)]
mod winrt;
mod work;

use std::path::PathBuf;

pub struct Args {
    pub data_dir: PathBuf,
    /// The linked computer whose Drift this is, by its id; none is this one's.
    pub computer: Option<String>,
    /// Use the sign-ins the app stores in the keychain, which a running Drift refreshes too, not its own.
    pub app_accounts: bool,
    pub session: Option<String>,
    /// Sent to the opened conversation at start, so a turn can be driven without typing.
    pub prompt: Option<String>,
    /// The base the window is drawn in; an unknown name is the default.
    pub theme: String,
    /// Opens the conversation at this message, counted from its first, not at its newest: a snapshot of what
    /// scrolling up reaches. `--top` is `--at 0`.
    pub at: Option<usize>,
    pub snapshot: Option<PathBuf>,
    /// Something made up to draw, so it can be looked at: a request card (`permission`, `question`, `async`), an open
    /// picker (`agents`, `models`, `levels`), every row open (`open`), or a draft (`/...`, `@...`).
    #[cfg(feature = "snapshot")]
    pub stage: Option<String>,
    /// A snapshot's size, for how a phone draws the window.
    pub size: Option<(f32, f32)>,
    /// How long after opening the snapshot is drawn.
    pub wait: u64,
}

impl Args {
    /// A plain start on `data_dir`.
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            computer: None,
            app_accounts: false,
            session: None,
            prompt: None,
            theme: String::new(),
            at: None,
            snapshot: None,
            #[cfg(feature = "snapshot")]
            stage: None,
            size: None,
            wait: 4,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn parse(data_dir: PathBuf, app_accounts: bool) -> Result<Args, String> {
    let mut args = Args {
        app_accounts,
        ..Args::new(data_dir)
    };
    let mut given = std::env::args().skip(1);
    while let Some(flag) = given.next() {
        let mut value = || given.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--data-dir" => args.data_dir = value()?.into(),
            "--app-accounts" => args.app_accounts = true,
            host::LIVE => {}
            "--session" => args.session = Some(value()?),
            "--prompt" => args.prompt = Some(value()?),
            "--theme" => args.theme = value()?,
            "--top" => args.at = Some(0),
            "--at" => args.at = Some(value()?.parse().map_err(|_| "--at takes a message number")?),
            "--snapshot" => args.snapshot = Some(value()?.into()),
            #[cfg(feature = "snapshot")]
            "--stage" => args.stage = Some(value()?),
            "--size" => {
                let size = value()?;
                let sides = size
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                args.size = Some(sides.ok_or("--size takes WIDTHxHEIGHT")?);
            }
            "--wait" => args.wait = value()?.parse().map_err(|_| "--wait needs seconds".to_string())?,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

fn main() {
    startup::mark("start");
    if let Some((client, args, started)) = host::start() {
        app::run(client, args, started);
    }
}
