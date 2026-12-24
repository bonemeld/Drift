//! Which Drift this is: the installed app, on the data and sign-ins of the version it replaced, or a build run from
//! anywhere else, which keeps to its own.

use std::path::{Path, PathBuf};

/// The installed app's name to Windows: its data folder, its notifications and its one running copy.
const APP: &str = "dev.drift.app";
const OTHER: &str = "dev.drift.next";

pub struct Install {
    pub installed: bool,
    pub data_dir: PathBuf,
}

impl Install {
    pub fn find() -> Self {
        let installed = std::env::current_exe().is_ok_and(|exe| beside_uninstaller(&exe));
        let (base, name) = match installed {
            true => ("APPDATA", APP),
            false => ("LOCALAPPDATA", "drift-gpui"),
        };
        let base = std::env::var_os(base).map_or_else(std::env::temp_dir, PathBuf::from);
        Self {
            installed,
            data_dir: base.join(name),
        }
    }

    pub fn identity(&self) -> &'static str {
        if self.installed { APP } else { OTHER }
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
        assert!(!here.data_dir.to_string_lossy().contains(APP));
    }
}
