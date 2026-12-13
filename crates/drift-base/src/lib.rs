//! What every crate of Drift stands on: ids, random hex, and the few places the operating system is touched directly.
//! It knows nothing of conversations or models, so a change above it never rebuilds it.

pub mod frontmatter;
pub mod id;
pub mod platform;

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).expect("system random source unavailable");

    hex_bytes(&buffer)
}

/// Lowercase hexadecimal with two digits for every byte, including leading zeros.
pub fn hex_bytes(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").expect("writing to a String cannot fail");
    }

    text
}
