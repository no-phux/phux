//! [`terminal`]: a terminal to make.

use phux_client_core::blocks::Opening;
use phux_core::block::{FlavorRef, Opaque};
use phux_core::resource::{LaunchSpec, TerminalLaunch};
use phux_protocol::v2::terminal::{COMMAND, CREATOR, OPTIONS, SHELL};

use super::link::LinkError;

/// A terminal that starts now: a command if one is given, else the person's
/// shell.
///
/// # Errors
///
/// [`LinkError::Nonsense`], for a launch that can't be written.
pub fn terminal(launch: TerminalLaunch) -> Result<Opening, LinkError> {
    fn broken(why: impl std::fmt::Display) -> LinkError {
        LinkError::Nonsense(why.to_string())
    }
    let flavor = if launch.argv.is_empty() {
        SHELL
    } else {
        COMMAND
    };
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(broken)?,
        flavor: flavor.parse().map_err(broken)?,
        from: None,
        base: None,
    };
    let launch = serde_json::to_vec(&LaunchSpec::Terminal(launch)).map_err(broken)?;
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: launch.into(),
    };
    Ok(Opening::new(made_by, options))
}
