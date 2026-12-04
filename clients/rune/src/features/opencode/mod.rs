//! OpenCode's own session timeline in an agent pane: `session-view` from
//! opencode-rune, drawn on phux's palette.
//!
//! Desktop only, and only in a build with the `opencode-view` feature while
//! `[labs] opencode-timeline` is on. An `AgentSession` whose provider is
//! `opencode` and that names its native session is then a place the window
//! can go, and its pane draws the timeline read-only. Everywhere else the
//! calls below answer as if the feature did not exist, so the window
//! behaves exactly as it does without it.
//!
//! Each shown pane asks its phux server where the session's OpenCode
//! server is and connects to it, through a forward when the server is
//! another machine (`live`); a pane that can't says why (`why`). The pane
//! in front, when it holds that endpoint, also writes: session-view's
//! composer and its permission and question docks (`compose`).
//!
//! Not yet here: the phone, attachments and fetching media.

use phux_client_runtime::control::AgentSessionDescriptor;

/// The provider slug an OpenCode agent session declares.
const PROVIDER: &str = "opencode";

/// OpenCode's own id for `agent`, when it is an OpenCode session that
/// declares one.
pub(crate) fn native_id(agent: &AgentSessionDescriptor) -> Option<&str> {
    (agent.provider.as_deref() == Some(PROVIDER))
        .then_some(agent.native_id.as_deref())
        .flatten()
        .filter(|id| !id.trim().is_empty())
}

#[cfg(feature = "opencode-view")]
mod compose;
#[cfg(feature = "opencode-view")]
mod host;
#[cfg(feature = "opencode-view")]
mod live;
#[cfg(feature = "opencode-view")]
mod state;
#[cfg(feature = "opencode-view")]
mod theme;
#[cfg(feature = "opencode-view")]
mod view;
#[cfg(feature = "opencode-view")]
mod why;

#[cfg(feature = "opencode-view")]
pub(crate) use state::OpenCode;
#[cfg(feature = "opencode-view")]
pub(crate) use view::{key, listen, overlays, owns_keys, pane, poll, shows};

#[cfg(not(feature = "opencode-view"))]
mod off;
#[cfg(not(feature = "opencode-view"))]
pub(crate) use off::{OpenCode, key, listen, overlays, owns_keys, pane, poll, shows};

#[cfg(test)]
mod tests;
