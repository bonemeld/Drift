//! How long each step of opening took, said to whoever launched Drift with its output captured.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// Says how long `step` came after the first one marked.
pub fn mark(step: &str) {
    let start = START.get_or_init(Instant::now);
    eprintln!("drift startup: {step} {} ms", start.elapsed().as_millis());
}
