//! A cell's film, to look at: with `RUNE_FILM_DIR` set (absolute, outside
//! the checkout), each cell whose name contains `RUNE_FILM` (all, unset)
//! paints every recorded frame through the GPU as the app does, and
//! writes `DIR/<cell>.png`: up to 32 of the frames that changed, spread
//! evenly, a quarter size, four to a row, left to right then down, and `DIR/<cell>.txt` naming each
//! one's frame number and time. `RUNE_FILM_CROP=x,y,w,h` (points) films
//! that region at full size instead. `just rune-film DIR [CELL]` runs it.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use rune::Runtime;
use rune::motion_gate::Run;

use crate::desk::Desk;
use crate::num;

/// How many frames a row holds.
const ACROSS: u32 = 4;
/// Pixels averaged into one on each side.
const SHRINK: u32 = 4;
/// The most frames a sheet shows, spread evenly over those that changed.
const MOST: usize = 32;

thread_local! {
    /// The cell this thread records.
    static CELL: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Name the cell this thread is about to record.
pub(super) fn recording(cell: &str) {
    CELL.with(|c| cell.clone_into(&mut c.borrow_mut()));
}

/// A film being shot, when this cell is filmed.
pub(super) struct Film {
    path: PathBuf,
    frames: Rc<RefCell<Vec<Shot>>>,
}

struct Shot {
    frame: usize,
    at: f64,
    size: (u32, u32),
    pixels: Vec<u8>,
}

impl Film {
    /// Film `run` when `RUNE_FILM_DIR` asks for this thread's cell.
    pub(super) fn start(run: &mut Run<Desk>) -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("RUNE_FILM_DIR")?);
        if let Err(refusal) = crate::test_support::snap::outside_checkout(&dir) {
            panic!("RUNE_FILM_DIR: {refusal}");
        }
        let cell = CELL.with(|c| c.borrow().clone());
        let wanted = std::env::var("RUNE_FILM").unwrap_or_default();
        if !cell.contains(&wanted) {
            return None;
        }
        std::fs::create_dir_all(&dir).expect("the film directory");
        let frames: Rc<RefCell<Vec<Shot>>> = Rc::default();
        let shots = Rc::clone(&frames);
        let gpu = crate::test_support::gpu();
        let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
        let mut renderer = rune::render::Renderer::new(&gpu.device, format);
        renderer.set_srgb_blend(true);
        run.rt.set_srgb_blend(true);
        let mut frame = 0;
        let dt = run.dt;
        let crop = region();
        run.pixels(move |rt: &mut Runtime<Desk>| {
            let scale = rt.env().scale;
            let size = (
                num::sat_u32(rt.viewport().0 * scale),
                num::sat_u32(rt.viewport().1 * scale),
            );
            let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, &mut renderer, rt, size);
            let small = crop.map_or_else(
                || shrink(&pixels, size),
                |region| cut(&pixels, size, region.map(|v| num::sat_u32(v * scale))),
            );
            let mut shots = shots.borrow_mut();
            if shots.last().is_none_or(|s| s.pixels != small) {
                shots.push(Shot {
                    frame,
                    #[expect(clippy::cast_precision_loss, reason = "a frame count")]
                    at: frame as f64 * dt,
                    size: crop.map_or((size.0 / SHRINK, size.1 / SHRINK), |[_, _, w, h]| {
                        (num::sat_u32(w * scale), num::sat_u32(h * scale))
                    }),
                    pixels: small,
                });
            }
            frame += 1;
            Some((size.0, size.1, pixels))
        });
        Some(Self {
            path: dir.join(cell.replace('/', "-")),
            frames,
        })
    }

    /// Write the contact sheet and its index.
    pub(super) fn wrap(self) {
        let all = self.frames.borrow();
        let Some(first) = all.first() else { return };
        let (w, h) = first.size;
        let step = all.len().div_ceil(MOST).max(1);
        let shots: Vec<&Shot> = all.iter().step_by(step).collect();
        let count = u32::try_from(shots.len()).unwrap_or(u32::MAX);
        let rows = count.div_ceil(ACROSS);
        let (sheet_w, sheet_h) = (w * ACROSS.min(count), h * rows);
        let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];
        let mut index = String::new();
        for (n, shot) in shots.iter().enumerate() {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            let (x0, y0) = ((n % ACROSS) * w, (n / ACROSS) * h);
            for y in 0..h {
                let from = (y * w * 4) as usize;
                let to = (((y0 + y) * sheet_w + x0) * 4) as usize;
                sheet[to..to + (w * 4) as usize]
                    .copy_from_slice(&shot.pixels[from..from + (w * 4) as usize]);
            }
            _ = writeln!(index, "{n}: frame {} at {:.3}s", shot.frame, shot.at);
        }
        rune::render::write_png(&self.path.with_extension("png"), sheet_w, sheet_h, &sheet)
            .expect("the film's sheet");
        std::fs::write(self.path.with_extension("txt"), index).expect("the film's index");
    }
}

/// `RUNE_FILM_CROP`: `x,y,w,h` in points, a region filmed at full size
/// in place of the whole window a quarter size.
fn region() -> Option<[f32; 4]> {
    let spec = std::env::var("RUNE_FILM_CROP").ok()?;
    let parts: Vec<f32> = spec
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    match parts[..] {
        [x, y, w, h] => Some([x, y, w, h]),
        _ => panic!("RUNE_FILM_CROP: x,y,w,h in points, not {spec:?}"),
    }
}

/// The `[x, y, w, h]` pixels of `pixels`, `size` big.
fn cut(pixels: &[u8], size: (u32, u32), [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    // A region starting past the window's edge films nothing of it.
    let (x, y) = (x.min(size.0), y.min(size.1));
    let (w, h) = (w.min(size.0 - x), h.min(size.1 - y));
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let at = ((row * size.0 + x) * 4) as usize;
        out.extend_from_slice(&pixels[at..at + (w * 4) as usize]);
    }
    out
}

/// `pixels`, `size` big, averaged down by [`SHRINK`] on each side.
fn shrink(pixels: &[u8], size: (u32, u32)) -> Vec<u8> {
    let (w, h) = (size.0 / SHRINK, size.1 / SHRINK);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..SHRINK {
                for dx in 0..SHRINK {
                    let at = (((y * SHRINK + dy) * size.0 + x * SHRINK + dx) * 4) as usize;
                    for (s, v) in sum.iter_mut().zip(&pixels[at..at + 4]) {
                        *s += u32::from(*v);
                    }
                }
            }
            let n = SHRINK * SHRINK;
            out.extend(sum.map(|s| u8::try_from(s / n).unwrap_or(u8::MAX)));
        }
    }
    out
}
