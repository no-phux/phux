//! What each cell's frames cost: with `MOTION_GATE_TIMES` set, the gate
//! prints a line a cell of the time each recorded frame took to run
//! (handlers, view, layout and paint, as the window's frame does), and how
//! many missed a 120 Hz display's budget. Motion can be smooth on the
//! virtual clock and still drop frames on a phone; this is where a gesture
//! that rebuilds the view on every move shows.
//!
//! `MOTION_GATE_TIMES=strict` (`just rune-motion-budget`) makes it a gate:
//! cells run one at a time, so no cell's frames wait on another's, and a
//! desktop cell whose p95 frame runs past the budget, or with more than
//! one in [`SLOW_ONE_IN`] of its frames past twice it, fails the run. A cell that
//! is slower by design says why in [`OVERRIDES`].
//!
//! Read it from an optimized build: the ordinary test build runs this
//! crate at opt-level 0, so `just rune-motion-budget` builds the gate
//! under its own `motion-budget` profile (`Cargo.toml`), optimized and
//! without debug assertions, as a release build runs.

use std::sync::{Mutex, PoisonError};

use rune::motion_gate::Recording;

/// A 120 Hz frame, in milliseconds.
const BUDGET: f32 = 1000.0 / 120.0;
/// One in this many of a cell's frames may run past twice [`BUDGET`]
/// (2%): a dropped frame now and then, never a stutter.
const SLOW_ONE_IN: usize = 50;

/// A desktop cell held to its own p95 (ms) instead of [`BUDGET`], and why.
/// Each row is a debt with its reason, as an allow row is: raise one only
/// with the cause named.
///
/// Empty because none is due: under the `motion-budget` profile every
/// desktop cell's p95 came in within [`BUDGET`], the slowest the trackpad
/// fling (5.6 ms) and a divider drag (5.0 ms), best of three runs
/// (MOTION.md, "The frame budget").
const OVERRIDES: &[(&str, f32, &str)] = &[];

/// One cell at a time under `strict`.
static SERIAL: Mutex<()> = Mutex::new(());
/// Each strict cell over its budget, as a line naming it.
static BREACHES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether the frame budget is a gate this run (`MOTION_GATE_TIMES=strict`).
fn strict() -> bool {
    std::env::var("MOTION_GATE_TIMES").is_ok_and(|mode| mode.trim() == "strict")
}

/// Play `scenario` as `cell`, alone when the budget is strict, and report
/// its frame times.
pub(super) fn timed(cell: &str, scenario: fn() -> Recording) -> Recording {
    let strict = strict();
    let alone = strict.then(|| SERIAL.lock().unwrap_or_else(PoisonError::into_inner));
    let rec = scenario();
    drop(alone);
    let breach = strict.then(|| breach(cell, &rec.frame_cpu_ms)).flatten();
    report(cell, &rec, breach.as_deref());
    if let Some(why) = breach {
        (BREACHES.lock().unwrap_or_else(PoisonError::into_inner)).push(format!("{cell}: {why}"));
    }
    rec
}

/// Fail the run, naming each cell, when a strict cell ran over its budget.
pub(super) fn verdict() {
    let all = BREACHES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .join("\n");
    assert!(all.is_empty(), "over the frame budget:\n{all}");
}

/// Print `rec`'s frame times under `cell`, when asked for: beside the
/// gate's report (`MOTION_GATE_OUT`, as `just rune-motion` reads it) with
/// `.times` added, else to stderr. `breach` is why it failed its budget.
fn report(cell: &str, rec: &Recording, breach: Option<&str>) {
    use std::fmt::Write as _;
    use std::io::Write as _;
    if std::env::var_os("MOTION_GATE_TIMES").is_none() {
        return;
    }
    let mut text = line(cell, &rec.frame_cpu_ms);
    if let Some(why) = breach {
        let _ = write!(text, "  OVER BUDGET: {why}");
    }
    text.push('\n');
    let Some(out) = std::env::var_os("MOTION_GATE_OUT") else {
        let _ = std::io::stderr().write_all(text.as_bytes());
        return;
    };
    let mut path = std::path::PathBuf::from(out).into_os_string();
    path.push(".times");
    // Cells run in parallel: one short append each.
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(mut file) = file {
        let _ = file.write_all(text.as_bytes());
    }
}

/// The `q` quantile of `ms`, nearest rank.
fn quantile(ms: &[f32], q: f64) -> f32 {
    let mut sorted = ms.to_vec();
    sorted.sort_by(f32::total_cmp);
    let last = u32::try_from(sorted.len().saturating_sub(1)).unwrap_or(u32::MAX);
    let at = crate::num::sat_usize((f64::from(last) * q).round());
    sorted.get(at).copied().unwrap_or(0.0)
}

fn line(cell: &str, ms: &[f32]) -> String {
    let over = ms.iter().filter(|&&t| t > BUDGET).count();
    format!(
        "frame ms  p50 {:6.2}  p95 {:6.2}  max {:6.2}  over budget {over:3}/{:<4}  {cell}",
        quantile(ms, 0.5),
        quantile(ms, 0.95),
        quantile(ms, 1.0),
        ms.len(),
    )
}

/// Why `cell`'s frames `ms` miss its budget, if they do. The phone's cells
/// are held by `MOTION_GATE_TIMES=1` reading, not here: their frames build
/// a touch form the desktop's budget was not set for.
fn breach(cell: &str, ms: &[f32]) -> Option<String> {
    if cell.starts_with("phone/") || ms.is_empty() {
        return None;
    }
    let cap = OVERRIDES
        .iter()
        .find(|(name, ..)| *name == cell)
        .map_or(BUDGET, |&(_, p95, _)| p95);
    let p95 = quantile(ms, 0.95);
    if p95 > cap {
        return Some(format!("p95 {p95:.2} ms past {cap:.2} ms"));
    }
    let slow = ms.iter().filter(|&&t| t > 2.0 * BUDGET).count();
    (slow * SLOW_ONE_IN > ms.len()).then(|| {
        format!(
            "{slow}/{} frames past {:.2} ms (one in {SLOW_ONE_IN} may be)",
            ms.len(),
            2.0 * BUDGET
        )
    })
}

#[test]
fn a_line_names_the_quantiles_and_the_frames_over_budget() {
    let ms = [1.0, 2.0, 3.0, 4.0, 20.0];
    let text = line("phone/x", &ms);
    assert!(text.contains("p50   3.00"), "{text}");
    assert!(text.contains("max  20.00"), "{text}");
    assert!(text.contains("over budget   1/5"), "{text}");
}

/// Five slow frames in a hundred hide under the p95 but are a stutter: past
/// the slow share, a breach. One is a dropped frame, within it. A phone
/// cell is not held, and a p95 over the budget is a breach on its own.
#[test]
fn a_stutter_or_a_slow_p95_breaks_the_budget() {
    let mut ms: Vec<f32> = [1.0, 2.0, 3.0].repeat(32);
    ms.truncate(95);
    ms.extend([20.0; 5]);
    assert!((quantile(&ms, 0.95) - 3.0).abs() <= 2.0, "the p95 is fast");
    let why = breach("sidebar/x", &ms).expect("a stutter breaks the budget");
    assert!(why.contains("5/100 frames"), "{why}");
    assert_eq!(breach("phone/x", &ms), None);

    let mut once: Vec<f32> = vec![2.0; 99];
    once.push(40.0);
    assert_eq!(breach("sidebar/x", &once), None, "one dropped frame");

    let slow = vec![9.0; 100];
    let why = breach("sidebar/x", &slow).expect("a slow p95");
    assert!(why.starts_with("p95 9.00"), "{why}");
}
