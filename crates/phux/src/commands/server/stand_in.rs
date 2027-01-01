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

/// Its name there. `tests/common/runner.rs` puts it there.
const NAME: &str = "phux-test-server";

pub(super) fn beside() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let program = std::env::current_exe().ok()?.with_file_name(NAME);
    program.is_file().then_some(program)
}

/// Be that program, with this one's process, arguments and environment. It can
/// not tell that it is for a development build, so it gets the profile said.
pub(super) fn run(program: &Path) -> ExitCode {
    let why = Command::new(program)
        .args(std::env::args_os().skip(1))
        .env("PHUX_PROFILE", phux_config::instance::profile())
        .exec();
    error!("server: {}: {why}", program.display());
    ExitCode::FAILURE
}
