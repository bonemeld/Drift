//! This computer's own files: picked, dropped on the window, saved to, and what Drift keeps beside its preferences.

use std::path::{Path, PathBuf};

use gpui_kit::{App, PathPromptOptions, Task};

use crate::i18n::{t, t_with};

/// A file the user gave the window, or why it could not be read.
pub struct File {
    pub name: String,
    pub bytes: Result<Vec<u8>, String>,
}

impl File {
    fn read(path: &Path) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
            .into_owned();
        let bytes = match path.is_dir() {
            true => Err(t("drift.composer.folderUnsupported").to_string()),
            false => std::fs::read(path).map_err(|_| t_with("drift.composer.fileReadFailed", &[("filename", &name)])),
        };
        Self { name, bytes }
    }
}

/// Asks for files and reads them; none when the user thinks better of it.
pub fn pick(several: bool, cx: &App) -> Task<Vec<File>> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: several,
        prompt: None,
    });
    cx.background_executor().spawn(async move {
        let paths = picked.await.ok().and_then(Result::ok).flatten().unwrap_or_default();
        paths.iter().map(|path| File::read(path)).collect()
    })
}

/// Reads files dropped on the window.
pub fn read(paths: Vec<PathBuf>, cx: &App) -> Task<Vec<File>> {
    cx.background_executor()
        .spawn(async move { paths.iter().map(|path| File::read(path)).collect() })
}

/// Asks for a folder with the system's own dialog, which only shows this computer's.
pub fn pick_folder(cx: &App) -> Option<Task<Option<String>>> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    Some(cx.background_executor().spawn(async move {
        let paths = picked.await.ok()?.ok()??;
        Some(paths.first()?.to_string_lossy().into_owned())
    }))
}

/// Where a file is to be saved.
pub struct Place(PathBuf);

/// Asks where to save a file called `name`; none when the user thinks better of it.
pub fn place(name: &str, cx: &App) -> Task<Option<Place>> {
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let picked = cx.prompt_for_new_path(&home, Some(name));
    cx.background_executor()
        .spawn(async move { picked.await.ok()?.ok()?.map(Place) })
}

impl Place {
    /// Saves the file, saying where it is.
    pub fn write(self, bytes: &[u8]) -> Result<String, String> {
        std::fs::write(&self.0, bytes).map_err(|error| error.to_string())?;
        Ok(self.0.display().to_string())
    }
}

/// What Drift keeps at `path`.
pub fn kept(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| error.to_string())
}

/// Keeps `bytes` at `path`, written whole beside the old file before taking its place.
pub fn keep(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let fresh = path.with_added_extension("new");
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&fresh, bytes))
        .and_then(|()| std::fs::rename(&fresh, path))
        .map_err(|error| error.to_string())
}
