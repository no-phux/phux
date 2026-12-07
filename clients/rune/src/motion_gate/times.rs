//! What each cell's frames cost: with `MOTION_GATE_TIMES` set, the gate
//! prints a line a cell of the time each recorded frame took to run
//! (handlers, view, layout and paint, as the window's frame does), and how
//! many missed a 120 Hz display's budget. Motion can be smooth on the
//! virtual clock and still drop frames on a phone; this is where a gesture
//! that rebuilds the view on every move shows.
//!
//! Read it from an optimized build: the gate's own profile is one.

use rune::motion_gate::Recording;

/// A 120 Hz frame, in milliseconds.
const BUDGET: f32 = 1000.0 / 120.0;

/// Print `rec`'s frame times under `cell`, when asked for: beside the
/// gate's report (`MOTION_GATE_OUT`, as `just rune-motion` reads it) with
/// `.times` added, else to stderr.
pub(super) fn report(cell: &str, rec: &Recording) {
    use std::io::Write as _;
    if std::env::var_os("MOTION_GATE_TIMES").is_none() {
        return;
    }
    let text = format!("{}\n", line(cell, &rec.frame_cpu_ms));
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

fn line(cell: &str, ms: &[f32]) -> String {
    let mut sorted = ms.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f64| {
        let last = u32::try_from(sorted.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let at = crate::num::sat_usize((f64::from(last) * q).round());
        sorted.get(at).copied().unwrap_or(0.0)
    };
    let over = ms.iter().filter(|&&t| t > BUDGET).count();
    format!(
        "frame ms  p50 {:6.2}  p95 {:6.2}  max {:6.2}  over budget {over:3}/{:<4}  {cell}",
        at(0.5),
        at(0.95),
        at(1.0),
        ms.len(),
    )
}

#[test]
fn a_line_names_the_quantiles_and_the_frames_over_budget() {
    let ms = [1.0, 2.0, 3.0, 4.0, 20.0];
    let text = line("phone/x", &ms);
    assert!(text.contains("p50   3.00"), "{text}");
    assert!(text.contains("max  20.00"), "{text}");
    assert!(text.contains("over budget   1/5"), "{text}");
}
