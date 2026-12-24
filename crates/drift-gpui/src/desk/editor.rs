//! Opening a file on this computer: in the user's editor at a line when one is found, else with the system's own
//! handler, never running a file that handler would execute.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use gpui_kit::App;

use crate::i18n::t_with;

/// Keeps a spawned editor from flashing a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum EditorKind {
    /// `--goto path:line:column`, as VS Code and its kin take it.
    GotoFlag,
    /// `path:line:column`, as Zed and Sublime Text take it.
    Location,
    NotepadPlus,
}

struct Editor {
    executable: PathBuf,
    kind: EditorKind,
}

/// Opens `path` at `line` in the editor, or as the system opens it; a program or script is shown in its folder instead.
pub fn open_file(path: &str, line: Option<u32>, cx: &mut App) -> Result<(), String> {
    let file = local_file(path)?;
    let launches = launches_code(path, &std::env::var("PATHEXT").unwrap_or_default());
    if (line.is_some() || launches) && open_positioned(path, line.unwrap_or(1).max(1)) {
        return Ok(());
    }
    match launches {
        true => cx.reveal_path(file),
        false => cx.open_with_system(file),
    }
    Ok(())
}

/// `path` as a file on this computer that exists: never a link, a share or a name the shell would complete.
fn local_file(path: &str) -> Result<&Path, String> {
    // The shell stops at a NUL, so `evil.exe\0.txt` would run evil.exe.
    if path.contains('\0') {
        return Err(t_with(
            "drift.file.notHere",
            &[("path", &path.replace('\0', "\u{2400}"))],
        ));
    }
    let file = Path::new(path);
    if !local_absolute(file) {
        return Err(t_with("drift.file.notHere", &[("path", path)]));
    }
    if !file.is_file() {
        return Err(t_with("drift.file.missing", &[("path", path)]));
    }
    Ok(file)
}

#[cfg(windows)]
fn local_absolute(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let shared = path.to_str().is_some_and(|text| {
        let mut start = text.chars();
        matches!((start.next(), start.next()), (Some('\\' | '/'), Some('\\' | '/')))
    });
    let disk = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    !shared && disk && path.is_absolute()
}

#[cfg(not(windows))]
fn local_absolute(path: &Path) -> bool {
    path.is_absolute()
}

/// Files the system's handler would run rather than show: programs, scripts, installers, shortcuts and disk images.
fn launches_code(path: &str, path_extensions: &str) -> bool {
    const LAUNCHERS: &[&str] = &[
        "app",
        "appimage",
        "appinstaller",
        "application",
        "appref-ms",
        "appx",
        "appxbundle",
        "bat",
        "chm",
        "cmd",
        "com",
        "command",
        "cpl",
        "desktop",
        "diagcab",
        "exe",
        "hta",
        "img",
        "inf",
        "iso",
        "jar",
        "jnlp",
        "js",
        "jse",
        "library-ms",
        "lnk",
        "msc",
        "msi",
        "msix",
        "msixbundle",
        "msp",
        "msu",
        "pif",
        "ps1",
        "ps1xml",
        "psc1",
        "psm1",
        "py",
        "pyw",
        "rdp",
        "reg",
        "scf",
        "scr",
        "search-ms",
        "searchconnector-ms",
        "settingcontent-ms",
        "sh",
        "url",
        "vb",
        "vbe",
        "vbs",
        "vhd",
        "vhdx",
        "website",
        "ws",
        "wsc",
        "wsf",
        "wsh",
        "xll",
    ];
    // Windows ignores trailing dots and spaces, so `run.bat.` still runs as a batch file.
    let name = path.trim_end_matches(['.', ' ']);
    let Some(extension) = Path::new(name).extension().and_then(|value| value.to_str()) else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    LAUNCHERS.contains(&extension.as_str())
        || path_extensions
            .split(';')
            .any(|known| known.trim().trim_start_matches('.').eq_ignore_ascii_case(&extension))
}

fn open_positioned(path: &str, line: u32) -> bool {
    static EDITOR: OnceLock<Option<Editor>> = OnceLock::new();
    let Some(editor) = EDITOR.get_or_init(detect_editor) else {
        return false;
    };
    let mut command = Command::new(&editor.executable);
    command
        .args(editor_arguments(editor.kind, path, line, 1))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(_) => false,
    }
}

fn editor_arguments(kind: EditorKind, path: &str, line: u32, column: u32) -> Vec<String> {
    let location = format!("{path}:{line}:{column}");
    match kind {
        EditorKind::GotoFlag => vec!["--goto".to_string(), location],
        EditorKind::Location => vec![location],
        EditorKind::NotepadPlus => vec![format!("-n{line}"), format!("-c{column}"), path.to_string()],
    }
}

/// The editor the environment names, else the first of the usual ones installed.
fn detect_editor() -> Option<Editor> {
    let named = ["DRIFT_EDITOR", "VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(|value| PathBuf::from(value.trim_matches('"')))
        .find(|path| path.is_file());
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let program = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let installed = [
        local
            .as_ref()
            .map(|root| root.join("Programs/Microsoft VS Code/Code.exe")),
        local
            .as_ref()
            .map(|root| root.join("Programs/Microsoft VS Code Insiders/Code - Insiders.exe")),
        local.as_ref().map(|root| root.join("Programs/Cursor/Cursor.exe")),
        local.as_ref().map(|root| root.join("Programs/Windsurf/Windsurf.exe")),
        local.as_ref().map(|root| root.join("Programs/Zed/Zed.exe")),
        program.as_ref().map(|root| root.join("Microsoft VS Code/Code.exe")),
        program.as_ref().map(|root| root.join("Sublime Text/sublime_text.exe")),
        program.as_ref().map(|root| root.join("Notepad++/notepad++.exe")),
    ];
    named
        .or_else(|| installed.into_iter().flatten().find(|path| path.is_file()))
        .map(|path| Editor {
            kind: editor_kind(&path),
            executable: path,
        })
}

fn editor_kind(path: &Path) -> EditorKind {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("notepad++") {
        return EditorKind::NotepadPlus;
    }
    if name.starts_with("zed") || name.starts_with("sublime") || name.starts_with("subl") {
        return EditorKind::Location;
    }
    EditorKind::GotoFlag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchable_files_are_never_handed_to_the_system() {
        let pathext = ".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WSF;.MSC;.CUSTOM";
        for path in [
            r"C:\repo\run.bat",
            r"C:\repo\tool.exe",
            r"C:\repo\run.bat. .",
            r"C:\repo\x.custom",
        ] {
            assert!(launches_code(path, pathext), "{path}");
        }
        assert!(!launches_code(r"C:\repo\notes.md", pathext));
    }

    #[test]
    fn each_editor_is_given_the_line_its_way() {
        assert_eq!(
            editor_arguments(EditorKind::GotoFlag, "a.rs", 3, 1),
            ["--goto", "a.rs:3:1"]
        );
        assert_eq!(
            editor_arguments(EditorKind::NotepadPlus, "a.rs", 3, 1),
            ["-n3", "-c1", "a.rs"]
        );
        assert_eq!(editor_kind(Path::new("C:/x/Zed.exe")), EditorKind::Location);
    }

    #[test]
    fn only_local_files_open() {
        assert!(local_file("relative.txt").is_err());
        assert!(local_file(r"\\server\share\a.txt").is_err());
        assert!(local_file("a\0.txt").is_err());
    }
}
