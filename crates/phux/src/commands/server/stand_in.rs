//! Another program in place of this server, for the end-to-end tests that
//! judge one (`just server-judge`).
//!
//! Every way to a server comes to `phux server` of the same file: a plain
//! start, `--ensure`, and the start that a command makes by itself. So the
//! program lies beside that file, where it is found also by a `phux` that a
//! test started with an empty environment. Only a development build looks.

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Where it is there. `tests/common/runner.rs` puts it there. In a folder of
/// this name it knows that it is a development build too, and keeps its files
/// where this `phux` looks for them.
const NAME: &str = "target/phux-test-server";

pub(super) fn beside() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let program = std::env::current_exe().ok()?.with_file_name(NAME);
    program.is_file().then_some(program)
}

/// Be that program, with this one's process, arguments and environment.
pub(super) fn run(program: &Path) -> ExitCode {
    let why = Command::new(program)
        .args(std::env::args_os().skip(1))
        .exec();
    error!("server: {}: {why}", program.display());
    ExitCode::FAILURE
}
