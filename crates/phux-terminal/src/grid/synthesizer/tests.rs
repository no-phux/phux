use super::*;
use libghostty_vt::Terminal as GhosttyTerminal;

fn fresh(cols: u16, rows: u16) -> GhosttyTerminal<'static, 'static> {
    {
        let mut terminal = GhosttyTerminal::new(cols, rows).expect("Terminal::new");
        terminal
            .set_scrollback_max_lines(Some(100))
            .expect("Terminal::new");
        terminal
    }
}

/// Each viewport row as right-trimmed text, skipping wide-cell tails.
fn render_grid(t: &GhosttyTerminal<'_, '_>) -> Vec<String> {
    let mut synth = SnapshotSynthesizer::new().expect("synthesizer");
    synth.screen_state(t, 0).expect("screen_state").lines
}

mod incremental;
mod kitty;
mod modes;
mod rendered;
mod screen_state;
mod scrollback;
mod snapshot;
mod styling;
mod wrap;
