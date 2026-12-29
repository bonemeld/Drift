//! Opens Drift again when it crashes, as a graphics driver can make it do; the turns it cut off then go on. A second
//! process of this program waits for the first to end. Windows' own restart needs its error reporting, often turned off.

use std::time::Duration;

/// Followed by the process to wait for, then by the arguments that one was started with.
const WATCH: &str = "--reopen-after";
/// What crashes sooner would do so again.
const LEAST: Duration = Duration::from_secs(60);

/// Starts the process that opens this one again.
pub fn after_a_crash() {
    #[cfg(windows)]
    if let Err(error) = native::start(&[WATCH.to_string(), std::process::id().to_string()]) {
        eprintln!("drift: it will not open again after a crash: {error}");
    }
}

/// Whether this is that process, which is done once this returns.
pub fn watched() -> bool {
    let mut given = std::env::args().skip(1);
    if given.next().as_deref() != Some(WATCH) {
        return false;
    }
    #[cfg(windows)]
    if let Some(process) = given.next().and_then(|id| id.parse().ok()) {
        native::watch(process);
    }
    true
}

/// Whether a process that ended with `code` after `ran` crashed and is worth opening again.
#[cfg(any(windows, test))]
fn reopens(code: u32, ran: Duration) -> bool {
    /// Ended by Ctrl+C or its console closing.
    const INTERRUPTED: u32 = 0xC000_013A;
    code >= 0xC000_0000 && code != INTERRUPTED && ran >= LEAST
}

/// The arguments the next start gets: not the prompt, which was sent.
#[cfg(any(windows, test))]
fn again(given: impl Iterator<Item = String>) -> Vec<String> {
    let mut given = given;
    let mut kept = Vec::new();
    while let Some(arg) = given.next() {
        match arg.as_str() {
            "--prompt" => drop(given.next()),
            _ => kept.push(arg),
        }
    }
    kept
}

#[cfg(windows)]
mod native {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };

    /// This program with `first` and then the arguments this one was given.
    pub fn start(first: &[String]) -> std::io::Result<()> {
        let skipped = if first.is_empty() { 3 } else { 1 };
        Command::new(std::env::current_exe()?)
            .args(first)
            .args(super::again(std::env::args().skip(skipped)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
    }

    pub fn watch(process: u32) {
        let since = Instant::now();
        let mut code = 0;
        // SAFETY: the handle is open until it is closed here, and `code` outlives the call that writes it.
        unsafe {
            let wanted = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            let Ok(handle) = OpenProcess(wanted, false, process) else {
                return;
            };
            WaitForSingleObject(handle, INFINITE);
            let _ = GetExitCodeProcess(handle, &mut code);
            let _ = CloseHandle(handle);
        }
        if super::reopens(code, since.elapsed()) {
            let _ = start(&[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_crash_after_a_while_opens_it_again() {
        let hour = Duration::from_secs(3600);
        let (driver, abort, closed, killed, interrupted) = (0xC000_0005, 0xC000_0409, 0, 1, 0xC000_013A);

        assert!(reopens(driver, hour) && reopens(abort, hour));
        assert!(!reopens(closed, hour) && !reopens(killed, hour) && !reopens(interrupted, hour));
        assert!(!reopens(driver, Duration::from_secs(5)));
    }

    #[test]
    fn the_next_start_gets_the_same_arguments_but_sends_no_prompt_again() {
        let given = ["--live", "--prompt", "do it", "--data-dir", r"C:\Drift Data"].map(String::from);

        assert_eq!(again(given.into_iter()), ["--live", "--data-dir", r"C:\Drift Data"]);
    }
}
