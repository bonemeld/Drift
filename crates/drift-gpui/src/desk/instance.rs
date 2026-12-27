//! One Drift to a data folder: opening it again brings the running window to the front instead.

use tokio::sync::mpsc::UnboundedReceiver;

/// What another launch finds.
pub enum Launch {
    /// This is the only one; each later launch sends a word here.
    First(UnboundedReceiver<()>),
    /// One runs already and has been asked to show itself.
    Again,
    /// The version before this one runs on the same data.
    Older,
}

#[cfg(windows)]
pub use native::launch;

#[cfg(not(windows))]
pub fn launch(_: &std::path::Path, _: bool) -> Launch {
    let (_, shown) = tokio::sync::mpsc::unbounded_channel();
    Launch::First(shown)
}

/// `folder` as part of a kernel object's name, which takes no backslashes and folds no case.
#[cfg(any(windows, test))]
fn key(folder: &std::path::Path) -> String {
    let folder = folder.to_string_lossy().to_lowercase();
    let key: String = folder
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let long = key.chars().count().saturating_sub(180);
    key.chars().skip(long).collect()
}

#[cfg(windows)]
mod native {
    use std::path::Path;

    use tokio::sync::mpsc::unbounded_channel;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::{HSTRING, Result};

    use super::{Launch, key};

    /// What the 2.6 line's shell takes while it runs, so neither starts beside the other.
    const OLDER: &str = "dev.drift.app-sim";

    /// Takes `name` for as long as this process runs; false when another has it.
    fn take(name: &str) -> Result<bool> {
        // SAFETY: the name outlives the call. The handle is left open on purpose: Windows closes it with the process.
        unsafe {
            let handle = CreateMutexW(None, false, &HSTRING::from(name))?;
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            if taken {
                CloseHandle(handle)?;
            }
            Ok(!taken)
        }
    }

    /// `replaces` says this is on the installed app's data, so must not run beside the version it replaced.
    pub fn launch(data_dir: &Path, replaces: bool) -> Launch {
        let (said, shown) = unbounded_channel();
        let name = key(data_dir);
        let event = HSTRING::from(format!("drift-show-{name}"));
        // SAFETY: the name outlives the call.
        let event = unsafe { CreateEventW(None, false, false, &event) };
        let (Ok(first), Ok(event)) = (take(&format!("drift-{name}")), event) else {
            return Launch::First(shown);
        };
        if !first {
            // SAFETY: the event is open. A window may only come to the front when the one in front lets it.
            unsafe {
                AllowSetForegroundWindow(ASFW_ANY).ok();
                SetEvent(event).ok();
            }
            return Launch::Again;
        }
        if replaces && take(OLDER).is_ok_and(|free| !free) {
            return Launch::Older;
        }

        let event = event.0 as usize;
        std::thread::spawn(move || {
            // SAFETY: the event stays open for the life of the process.
            while unsafe { WaitForSingleObject(HANDLE(event as _), INFINITE) } == WAIT_OBJECT_0 {
                if said.send(()).is_err() {
                    break;
                }
            }
        });
        Launch::First(shown)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_second_launch_on_the_same_folder_shows_the_first() {
            let folder = std::env::temp_dir().join(format!("drift-instance-{}", std::process::id()));
            let Launch::First(mut shown) = launch(&folder, false) else {
                panic!("nothing else runs on a folder of its own");
            };
            let again = Path::new(&folder.to_string_lossy().to_uppercase()).to_path_buf();
            assert!(matches!(launch(&again, false), Launch::Again));
            assert_eq!(shown.blocking_recv(), Some(()));
            assert!(matches!(launch(&folder.join("other"), false), Launch::First(_)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_folder_is_named_by_its_end() {
        let long = std::path::PathBuf::from(format!("C:\\{}\\Drift Data", "x".repeat(300)));
        assert_eq!(key(&long).chars().count(), 180);
        assert!(key(&long).ends_with("x-drift-data"));
    }
}
