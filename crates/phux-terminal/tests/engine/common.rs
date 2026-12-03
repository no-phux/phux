//! Helpers shared by the engine suites.

use std::time::Duration;

use libghostty_vt::Terminal as GhosttyTerminal;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_terminal::actor::ResourceOutput;
use phux_terminal::pty::CommandBuilder;
use tokio::sync::broadcast;

/// `/bin/sh -c script`.
pub(crate) fn sh(script: &str) -> CommandBuilder {
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", script]);
    cmd
}

/// An unmodified press of a text-less key (Enter, Escape, arrows, ...).
pub(crate) const fn named_key(key: PhysicalKey) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: None,
        unshifted_codepoint: None,
    }
}

/// A 200-line-scrollback terminal.
pub(crate) fn fresh(cols: u16, rows: u16) -> GhosttyTerminal<'static, 'static> {
    let mut terminal = GhosttyTerminal::new(cols, rows).unwrap();
    terminal.set_scrollback_max_lines(Some(200)).unwrap();
    terminal
}

/// Viewport rows as right-trimmed text, skipping wide-cell tails.
pub(crate) fn render_grid(t: &GhosttyTerminal<'_, '_>) -> Vec<String> {
    let mut synth = phux_terminal::grid::SnapshotSynthesizer::new().unwrap();
    synth.screen_state(t, 0).unwrap().lines
}

/// Drain a pane's output broadcast until `needle` appears. A lag is a hard
/// failure: callers compare byte streams, so dropped chunks void the check.
pub(crate) async fn collect_until(
    rx: &mut broadcast::Receiver<ResourceOutput>,
    needle: &[u8],
) -> Vec<u8> {
    let work = async {
        let mut acc = Vec::new();
        loop {
            match rx.recv().await {
                Ok(ResourceOutput::Live { bytes, .. } | ResourceOutput::Resync { bytes, .. }) => {
                    acc.extend_from_slice(&bytes);
                    if acc.windows(needle.len()).any(|w| w == needle) {
                        return acc;
                    }
                }
                Ok(ResourceOutput::Control { .. }) => {}
                Err(e) => panic!("broadcast {e:?} before {needle:?}; acc={acc:?}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {needle:?} on the broadcast"))
}
