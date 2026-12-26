//! What a person should know after an update, in the words of the build that
//! was installed. The one that installs it was made before, and can't know.

use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

/// Let the phux at `installed` say it. One that does not know how says nothing.
pub(super) fn ask(installed: &Path) {
    let mut asked = Command::new(installed);
    asked.args(["update", "--after"]).stdin(Stdio::null());
    // In a pane this names the server of that pane.
    asked.env_remove("PHUX_SOCKET");
    if let Ok(said) = asked.output()
        && said.status.success()
        && !said.stdout.is_empty()
    {
        outln!("{}", String::from_utf8_lossy(&said.stdout).trim_end());
    }
}

/// Say it as the build that was just installed.
pub(super) fn say() -> ExitCode {
    #[cfg(feature = "line2")]
    if let Some(said) = crate::commands::two::after_update() {
        outln!("{said}");
    }
    ExitCode::SUCCESS
}
