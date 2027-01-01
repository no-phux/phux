use std::path::PathBuf;

use super::runner;

/// Names a released `phux` that takes the turns of the Rust program, as the one
/// before an update does. It has another build, so each turn hands the store over.
const RELEASED: &str = "PHUX_TEST_TURNS_WITH";

/// The Rust program, and the one that is judged.
pub(super) fn both() -> [PathBuf; 2] {
    let judged = PathBuf::from(runner::phux_bin());
    let released = std::env::var_os(RELEASED).map(PathBuf::from);
    let rust = released.unwrap_or_else(|| runner::rust_one(&judged));
    [rust, judged]
}

/// Whether another command line than the Rust one is judged.
pub(super) fn is_another() -> bool {
    std::env::var_os("PHUX_TEST_CLI").is_some()
}

/// Where another command line is judged, the Rust one must not answer for it, or
/// these tests would only see one program.
pub(super) fn differ() {
    if !is_another() {
        return;
    }
    let lacks = std::env::var("PHUX_TEST_CLI_LACKS").unwrap_or_default();
    let mut lacks = lacks.split(',');
    let is_rust = lacks.any(|word| ["mail", "claim"].contains(&word));
    assert!(!is_rust, "both programs have the same `mail` and `claim`");
}
