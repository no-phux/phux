use super::*;
use libghostty_vt::{Terminal as GhosttyTerminal, color::Rgb as RgbColor, style::Style};

fn fresh(cols: u16, rows: u16) -> GhosttyTerminal<'static> {
    {
        let mut terminal = GhosttyTerminal::new(cols, rows).expect("Terminal::new");
        terminal
            .set_scrollback_max_lines(Some(100))
            .expect("Terminal::new");
        terminal
    }
}

/// Each viewport row as right-trimmed text, skipping wide-cell tails.
fn render_grid(t: &GhosttyTerminal<'_>) -> Vec<String> {
    let mut synth = SnapshotSynthesizer::new().expect("synthesizer");
    synth.screen_state(t, 0).expect("screen_state").lines
}

mod blanks;
mod kitty;
mod modes;
mod palette;
mod pool;
mod recorded;
mod rendered;
mod screen_state;
mod scrollback;
mod snapshot;
mod styling;
mod wrap;
