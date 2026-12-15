//! The terminal review family: the grid itself over VT torture screens
//! (`fixtures`), in the house dark and light themes and Nord, at 1x and
//! 2x. Box joins, Powerline seams, underline styles, block snapping, script
//! fallback and cursor shapes get before/after evidence:
//! `just rune-snap DIR terminal_rendering` writes
//! `DIR/terminal/<fixture>-<theme>-<s>x.png`
//! and `just rune-review` packages them.
//!
//! Without `RUNE_SNAP_DIR` each screen is still built once, without a GPU,
//! so `cargo test` stays as fast as before.

use std::sync::Arc;

use phux_client_runtime::{Client, ViewId};
use rune::{Cx, El, Env, Live, el};

use super::{DEFAULT_FONT_SIZE, Ink, Metrics, Reader, background, caret, paint};
use crate::test_support::terminal::Replica;
use crate::theme::{Selection, Theme};

mod fixtures;

/// The family's directory under `RUNE_SNAP_DIR`.
pub(crate) const FAMILY: &str = "terminal";
/// The logical window every frame paints: room for 120 × 40 cells of a
/// 13-point face.
pub(crate) const VIEWPORT: (u16, u16) = (1000, 700);
/// The themes each screen is painted in.
pub(crate) const THEMES: [&str; 3] = ["phux", "phux-light", "nord"];
pub(crate) const SCALES: [u16; 2] = [1, 2];
const COLS: u16 = 120;
const ROWS: u16 = 40;

/// Every screen's name, as its frames are named.
pub(crate) fn names() -> Vec<&'static str> {
    fixtures::all().into_iter().map(|f| f.name).collect()
}

/// One pane with its cursor, over the frame's own background.
struct Shot {
    client: Arc<Client>,
    view: ViewId,
    metrics: Metrics,
    focused: bool,
    glow: Live<f32>,
    tick: u64,
}

fn shot(state: &Shot, _: &mut Cx<Shot>) -> El {
    let frame = state.client.acquire_view(state.view).expect("a frame");
    let m = &state.metrics;
    let ink = Ink::plain(Selection::system());
    let grid = paint(&frame, (state.focused, true), m, ink, false, Reader::Off);
    let cursor = caret(&frame, state.focused, m, ink, (&state.glow).into(), None);
    let pane = el()
        .size(
            f32::from(frame.cols) * m.cell_w,
            f32::from(frame.rows) * m.cell_h,
        )
        .child(grid)
        .children(cursor);
    el().w_full().h_full().fill(background(&frame)).child(pane)
}

/// The built-in theme `id` names, never a local Omarchy or Ghostty theme of
/// the same name: the frames are the same on every machine.
fn theme(id: &str) -> &'static Theme {
    crate::theme::themes()
        .iter()
        .find(|theme| theme.id == id)
        .unwrap_or_else(|| panic!("the catalog ships {id}"))
}

#[test]
fn terminal_rendering_visual_review_frames() {
    let painting = crate::test_support::snap::dir(FAMILY).is_some();
    let mut replica = Replica::new(COLS, ROWS, 1);
    let scales: &[u16] = if painting { &SCALES } else { &[2] };
    let themes: &[&str] = if painting { &THEMES } else { &THEMES[..1] };
    for &scale in scales {
        let s = f32::from(scale);
        let viewport = (f32::from(VIEWPORT.0), f32::from(VIEWPORT.1));
        let state = Shot {
            client: Arc::clone(&replica.client),
            view: replica.views[0],
            metrics: Metrics::new(DEFAULT_FONT_SIZE, s),
            focused: true,
            glow: Live::new(1.0),
            tick: 0,
        };
        let mut rt = crate::test_support::runtime(state, shot, viewport, Env::new(true, s));
        rt.set_srgb_blend(true);
        rt.state.metrics = rune::text::lend(&mut rt.text, || Metrics::new(DEFAULT_FONT_SIZE, s));
        let m = rt.state.metrics;
        assert!(
            f32::from(COLS) * m.cell_w <= viewport.0 && f32::from(ROWS) * m.cell_h <= viewport.1,
            "120 × 40 cells fit the viewport at {scale}x: {m:?}"
        );
        let mut camera = painting.then(|| {
            let gpu = crate::test_support::gpu();
            let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
            let mut renderer = rune::render::Renderer::new(&gpu.device, format);
            renderer.set_srgb_blend(true);
            (gpu, renderer)
        });
        for &id in themes {
            let palette = theme(id).terminal();
            replica
                .client
                .with_control(|control| control.set_terminal_theme(Some(palette)));
            for fixture in fixtures::all() {
                let shows = if fixture.cursor.is_some() { "h" } else { "l" };
                replica.feed(&format!(
                    "\x1b[0m\x1b[2J\x1b[H\x1b[0 q{}\x1b[?25{shows}",
                    fixture.bytes
                ));
                rt.state.focused = fixture.cursor.unwrap_or(true);
                rt.update(|state, _| state.tick += 1);
                rt.frame(1.0 / 60.0);
                // A new theme's colours spring in, as in the app: the still
                // is the settled screen.
                for _ in 0..60 {
                    if !rt.animating {
                        break;
                    }
                    rt.frame(0.25);
                }
                assert!(
                    rt.elements().len() > usize::from(ROWS),
                    "{} drew its rows",
                    fixture.name
                );
                let Some((gpu, renderer)) = &mut camera else {
                    continue;
                };
                let size = (u32::from(VIEWPORT.0 * scale), u32::from(VIEWPORT.1 * scale));
                let pixels =
                    crate::ui::offscreen_as_app_with_renderer(gpu, renderer, &mut rt, size);
                let name = format!("{}-{id}-{scale}x", fixture.name);
                if let Some(dir) = crate::test_support::snap::dir(FAMILY) {
                    let path = dir.join(format!("{name}.png"));
                    let scenario = format!("terminal grid: {} in {id}", fixture.name);
                    crate::test_support::snap::write_tree(
                        &path,
                        &rt,
                        (size, &pixels),
                        &scenario,
                        id,
                    );
                }
            }
        }
    }
}
