//! The command line of this process.

use std::ffi::OsString;
use std::sync::OnceLock;

static ARGV: OnceLock<Vec<OsString>> = OnceLock::new();

/// Take `words` for the command line, when they came another way. Before
/// anything has asked for it.
pub fn set(words: Vec<OsString>) {
    drop(ARGV.set(words));
}

/// The program and its words.
pub fn argv() -> &'static [OsString] {
    ARGV.get_or_init(|| std::env::args_os().collect())
}

#[must_use]
pub fn json_output_requested() -> bool {
    // usage-rs treats attached values as the same presence flag, even false
    // or an empty value. Match that grammar before parser/preflight errors.
    argv().iter().take_while(|arg| *arg != "--").any(|arg| {
        let bytes = arg.as_encoded_bytes();
        bytes == b"--json" || bytes.starts_with(b"--json=")
    })
}
