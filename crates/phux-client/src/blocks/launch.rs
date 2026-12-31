//! [`terminal`]: a terminal to make. [`opening`]: anything else.

use phux_client_core::blocks::Opening;
use phux_core::block::{FlavorRef, Opaque};
use phux_core::resource::{LaunchSpec, TerminalLaunch};
use phux_protocol::v2::terminal::{COMMAND, CREATOR, OPTIONS, SHELL};

use super::link::LinkError;

fn broken(why: impl std::fmt::Display) -> LinkError {
    LinkError::Nonsense(why.to_string())
}

/// A terminal that starts now: a command if one is given, else the person's
/// shell.
///
/// # Errors
///
/// [`LinkError::Nonsense`], for a launch that can't be written.
pub fn terminal(launch: TerminalLaunch) -> Result<Opening, LinkError> {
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

/// A block of `creator` that starts now, with `options` in JSON.
///
/// # Errors
///
/// [`LinkError::Nonsense`], for names that are none or options that can't be
/// written.
pub fn opening(
    creator: &str,
    flavor: &str,
    options: &impl serde::Serialize,
) -> Result<Opening, LinkError> {
    let made_by = FlavorRef {
        creator: creator.parse().map_err(broken)?,
        flavor: flavor.parse().map_err(broken)?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: "application/json".into(),
        bytes: serde_json::to_vec(options).map_err(broken)?.into(),
    };
    Ok(Opening::new(made_by, options))
}
