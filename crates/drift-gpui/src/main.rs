//! Drift's window drawn with GPUI instead of a webview, on the engine linked in process: a prototype to judge a port.
//! `drift-gpui [--data-dir DIR] [--app-accounts] [--session ID] [--prompt TEXT] [--theme BASE] [--top | --at N] [--snapshot FILE.png [--wait SECONDS]]`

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
mod browser;
mod browser_keys;
mod choice;
mod clock;
mod comments;
mod composer;
mod debug;
mod design;
mod diff;
mod dock;
mod drafts;
mod editor;
mod engine;
mod find;
mod i18n;
mod keybinds;
mod lightbox;
mod linking;
mod links;
mod logos;
mod mention;
mod menus;
mod meter;
mod modal;
mod model_details;
mod models;
mod nav;
mod palette;
mod pdf;
mod picker;
mod prefs;
mod preview;
mod queue;
mod review;
mod search;
mod settings;
mod sidebar;
mod sidebar_keys;
mod slash;
mod sound;
#[cfg(feature = "snapshot")]
mod stage;
mod thinking;
mod tools;
mod transcript;
mod ultra;
mod usage;
mod viewer;
mod voice;
mod walk;
#[cfg(windows)]
mod winrt;
mod work;

use std::path::PathBuf;

pub struct Args {
    pub data_dir: PathBuf,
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
    /// How long after opening the snapshot is drawn.
    pub wait: u64,
}

fn parse() -> Result<Args, String> {
    let mut args = Args {
        data_dir: default_data_dir(),
        app_accounts: false,
        session: None,
        prompt: None,
        theme: String::new(),
        at: None,
        snapshot: None,
        #[cfg(feature = "snapshot")]
        stage: None,
        wait: 4,
    };
    let mut given = std::env::args().skip(1);
    while let Some(flag) = given.next() {
        let mut value = || given.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--data-dir" => args.data_dir = value()?.into(),
            "--app-accounts" => args.app_accounts = true,
            "--session" => args.session = Some(value()?),
            "--prompt" => args.prompt = Some(value()?),
            "--theme" => args.theme = value()?,
            "--top" => args.at = Some(0),
            "--at" => args.at = Some(value()?.parse().map_err(|_| "--at takes a message number")?),
            "--snapshot" => args.snapshot = Some(value()?.into()),
            #[cfg(feature = "snapshot")]
            "--stage" => args.stage = Some(value()?),
            "--wait" => args.wait = value()?.parse().map_err(|_| "--wait needs seconds".to_string())?,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

/// Its own folder, never the app's: two engines on one `drift.db` would both think they own it.
fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("drift-gpui")
}

fn main() {
    // reqwest is built without a bundled TLS provider so the engine can share its host's.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args = parse().unwrap_or_else(|message| {
        eprintln!("drift-gpui: {message}");
        std::process::exit(2);
    });
    let local = engine::Local::open(&args.data_dir, args.app_accounts).unwrap_or_else(|error| {
        eprintln!("drift-gpui: {error}");
        std::process::exit(1);
    });
    let remote = local.remote();
    app::run(engine::Client::new(local), remote, args);
}
