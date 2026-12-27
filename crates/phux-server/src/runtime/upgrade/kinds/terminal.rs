//! Carrying Terminals across a graceful upgrade (ADR-0032): each live pane's
//! PTY and replay snapshot at the cut, an engine that re-adopts them in the
//! resumed image. The tree around the panes is the host's.

use futures_util::stream::StreamExt as _;

#[cfg(test)]
use phux_terminal::{TerminalActor, TerminalActorBundle};

#[path = "terminal_agent_record.rs"]
mod agent_record;

mod painted_blanks;

/// `OSC 2 ; title ST`, with control characters dropped so a title can
/// neither terminate the sequence early nor smuggle another one in.
pub(crate) fn osc_title_sequence(title: &str) -> Vec<u8> {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    let mut seq = Vec::with_capacity(clean.len() + 6);
    seq.extend_from_slice(b"\x1b]2;");
    seq.extend_from_slice(clean.as_bytes());
    seq.extend_from_slice(b"\x1b\\");
    seq
}

/// Build a pane actor around its inherited PTY, or a PTY-less actor that
/// replays its snapshot. Only one of the two PTY ids is corruption.
#[cfg(test)]
fn pane_actor_bundle(
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
) -> Result<TerminalActorBundle, RebuildError> {
    let boxed = |error| RebuildError::Actor(Box::new(error));
    Ok(match (p.master_fd, p.child_pid) {
        (Some(master_fd), Some(child_pid)) => TerminalActor::new_with_adopted_pty(
            master_fd,
            child_pid,
            p.cols,
            p.rows,
            scrollback,
            CancellationToken::new(),
            &EngineState::drawn(pane_seed(p)),
        )
        .map_err(boxed)?,
        (None, None) => {
            TerminalActor::new_with_seed(p.cols, p.rows, &pane_seed(p)).map_err(boxed)?
        }
        _ => {
            return Err(RebuildError::InvalidPtyPair { wire_id: p.wire_id });
        }
    })
}

/// Rebuild one pane, letting `wire` install its sinks before the actor runs.
#[cfg(test)]
pub(crate) fn rebuild_pane<W>(
    core: ResourceId,
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
    wire: impl FnOnce(ResourceId, &mut TerminalActor) -> W,
) -> Result<RebuiltPane<W>, RebuildError> {
    let TerminalActorBundle {
        mut actor,
        handle,
        token,
        exit_notify,
        ..
    } = pane_actor_bundle(p, scrollback)?;
    let wired = wire(core, &mut actor);
    Ok(RebuiltPane {
        handle,
        token,
        engine: Box::pin(actor.run()),
        exit_notify,
        wired,
    })
}

/// A rebuild with no wiring, for tests of the tree alone.
#[cfg(test)]
pub(crate) fn unwired(
    core: ResourceId,
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
) -> Result<RebuiltPane<()>, RebuildError> {
    rebuild_pane(core, p, scrollback, |_, _| ())
}

#[cfg(test)]
mod tests {
    /// A replayed title cannot break out of its `OSC 2`.
    #[test]
    fn the_replayed_title_drops_control_characters() {
        assert_eq!(
            super::osc_title_sequence("a\x07b\x1b]0;c"),
            b"\x1b]2;ab]0;c\x1b\\".to_vec()
        );
    }

    /// Only what an older image wrote is mended: the newer one keeps a
    /// program's own spaces.
    #[test]
    fn only_an_older_replay_loses_the_spaces_at_the_end_of_a_row()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut stored = serde_json::json!({
            "wire_id": 1, "window_wire_id": 1, "cols": 6, "rows": 2, "cwd": "/", "term": "t",
            "vt_replay_bytes": b"ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H",
        });
        let seed = |stored: &serde_json::Value| {
            serde_json::from_value(stored.clone()).map(|pane| super::pane_seed(&pane))
        };
        assert_eq!(seed(&stored)?, b"ab\x1b[2;1Hcd\x1b[0m\x1b[2;3H");
        stored["blanks_erased"] = true.into();
        assert_eq!(seed(&stored)?, b"ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H");
        Ok(())
    }
}
