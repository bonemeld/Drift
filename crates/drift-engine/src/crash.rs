//! A record of what killed the process. A release build aborts on a panic with its symbols stripped, which
//! would otherwise leave nothing behind but an exit code in the system's event log.

use std::backtrace::Backtrace;
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "crash.log";
/// A log past this is started over: by then its oldest entries explain nothing current.
const MAX_BYTES: u64 = 1024 * 1024;

/// Has every panic of this process written itself to `crash.log` in `data_dir` before it is reported as usual.
/// The first data directory given keeps the log.
pub fn record_in(data_dir: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let path = data_dir.join(FILE);
    ONCE.call_once(|| {
        let reported = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let place = info.location().map(ToString::to_string).unwrap_or_default();
            let message = info.payload_as_str().unwrap_or("a panic without a message");
            let _ = write(&path, &place, message, &Backtrace::force_capture().to_string());
            reported(info);
        }));
    });
}

/// Appends one entry: when, which build and thread, where, what, and the stack.
fn write(path: &Path, place: &str, message: &str, backtrace: &str) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|log| log.len() > MAX_BYTES) {
        std::fs::remove_file(path)?;
    }
    let when = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let thread = std::thread::current();
    let thread = thread.name().unwrap_or("unnamed");
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(path)?;

    write!(
        log,
        "{when} drift {} thread '{thread}' panicked at {place}:\n{message}\n{backtrace}\n\n",
        crate::VERSION
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_says_when_where_and_what_and_a_full_log_starts_over() {
        let path = crate::platform::temp::test_run().join(format!("crash-{}.log", crate::random_hex(4)));

        write(&path, "src/a.rs:4:9", "index out of bounds", "0: frame").unwrap();
        write(&path, "src/b.rs:1:1", "second", "").unwrap();

        let log = std::fs::read_to_string(&path).unwrap();
        let first = log.lines().next().unwrap();
        assert!(first.contains(&format!("drift {} thread '", crate::VERSION)), "{first}");
        assert!(first.ends_with("panicked at src/a.rs:4:9:"), "{first}");
        assert!(log.contains("\nindex out of bounds\n0: frame\n\n"), "{log}");
        assert!(
            log.contains("panicked at src/b.rs:1:1:\nsecond\n"),
            "both entries are kept: {log}"
        );

        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        write(&path, "src/c.rs:2:2", "third", "").unwrap();
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(
            log.len() < 1024 && log.contains("third"),
            "the full log was started over"
        );
    }
}
