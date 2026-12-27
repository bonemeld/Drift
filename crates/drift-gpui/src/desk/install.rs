//! Which Drift this is: the installed app, on the data and sign-ins of the version it replaced, or a build run from
//! anywhere else, which keeps to its own unless it is started with `--live`.

use std::path::{Path, PathBuf};

/// The installed app's name to Windows: its data folder, its notifications and its one running copy.
const APP: &str = "dev.drift.app";
const OTHER: &str = "dev.drift.next";
/// Remote Access in a build run from anywhere else, so it and the installed app can both have it on.
const OTHER_PORT: u16 = drift_pairing::PORT + 1;

/// Has a build run from anywhere else take the installed app's place, on its data and sign-ins.
pub const LIVE: &str = "--live";

pub struct Install {
    /// The installer put it here, so it can update itself.
    pub installed: bool,
    /// On the installed app's data and sign-ins, so never beside the version it replaces.
    pub live: bool,
    pub data_dir: PathBuf,
}

impl Install {
    pub fn find() -> Self {
        let installed = std::env::current_exe().is_ok_and(|exe| beside_uninstaller(&exe));
        Self::on(installed, std::env::args().any(|flag| flag == LIVE))
    }

    fn on(installed: bool, asked: bool) -> Self {
        let live = installed || asked;
        let (base, name) = match live {
            true => ("APPDATA", APP),
            false => ("LOCALAPPDATA", "drift-gpui"),
        };
        let base = std::env::var_os(base).map_or_else(std::env::temp_dir, PathBuf::from);
        Self {
            installed,
            live,
            data_dir: base.join(name),
        }
    }

    pub fn identity(&self) -> &'static str {
        if self.live { APP } else { OTHER }
    }

    /// Where Remote Access listens.
    pub fn port(&self) -> u16 {
        if self.live { drift_pairing::PORT } else { OTHER_PORT }
    }
}

/// The installer leaves its uninstaller beside the app, and nothing else does.
fn beside_uninstaller(exe: &Path) -> bool {
    exe.parent()
        .is_some_and(|folder| folder.join("uninstall.exe").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_run_from_anywhere_else_keeps_off_the_apps_data() {
        let here = Install::find();
        assert!(!here.installed);
        assert_eq!(here.identity(), OTHER);
        assert_ne!(here.port(), drift_pairing::PORT);
        assert!(!here.data_dir.to_string_lossy().contains(APP));
    }

    #[test]
    fn a_build_asked_onto_the_apps_data_takes_its_place_but_does_not_update_it() {
        let (asked, app) = (Install::on(false, true), Install::on(true, false));
        assert!(asked.live && !asked.installed);
        assert_eq!(asked.identity(), app.identity());
        assert_eq!(asked.port(), app.port());
        assert_eq!(asked.data_dir, app.data_dir);
    }
}
