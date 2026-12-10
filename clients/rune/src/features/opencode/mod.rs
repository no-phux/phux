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
//! composer, with its agent and model pickers and files, and its
//! permission and question docks (`compose`).
//!
//! The phone form follows only its selected conversation. Its focused
//! composer uses the same OpenCode endpoint as the desktop.

use phux_client_runtime::control::AgentSessionDescriptor;
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, KeyEvent, Tx, Waker};

use crate::desk::Desk;
use crate::ui::tokens::Tokens;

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
mod lifecycle;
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
pub(crate) use lifecycle::{before_poll, shutdown};
#[cfg(feature = "opencode-view")]
pub(crate) use state::OpenCode;
#[cfg(feature = "opencode-view")]
pub(crate) use view::{key, listen, overlays, owns_keys, pane, poll, shows};

#[cfg(not(feature = "opencode-view"))]
mod off;
#[cfg(not(feature = "opencode-view"))]
pub(crate) use off::{
    OpenCode, before_poll, key, listen, overlays, owns_keys, pane, poll, shows, shutdown,
};

/// The timeline's seams: its pane and overlays, the keyboard while its
/// composer or a dock has it, and following its sessions each poll.
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {
    fn before_poll(&self, desk: &mut Desk) -> bool {
        before_poll(desk)
    }

    fn shutdown(&self, desk: &mut Desk) {
        shutdown(desk);
    }

    fn listen(&self, desk: &mut Desk, waker: &Waker) {
        listen(desk, waker);
    }

    fn poll(&self, desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
        poll(desk, clock, tx)
    }

    fn lists(&self, agent: &AgentSessionDescriptor) -> bool {
        native_id(agent).is_some()
    }

    fn draws(&self, desk: &Desk, id: &ResourceId) -> Option<&'static str> {
        shows(desk, id).then_some("OpenCode timeline")
    }

    fn pane(&self, desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
        pane(desk, id, t)
    }

    fn overlays(&self, desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) {
        overlays(desk, t, cx);
    }

    fn owns_keys(&self, desk: &Desk) -> bool {
        owns_keys(desk)
    }

    fn key(&self, desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
        key(desk, event, tx)
    }
}

#[cfg(test)]
mod tests;
