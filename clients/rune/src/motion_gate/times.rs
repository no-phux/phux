//! What each cell's frames cost: with `MOTION_GATE_TIMES` set, the gate
//! prints a line a cell of the time each recorded frame took to run
//! (handlers, view, layout and paint, as the window's frame does), and how
//! many missed a 120 Hz display's budget. Motion can be smooth on the
//! virtual clock and still drop frames on a phone; this is where a gesture
//! that rebuilds the view on every move shows.
//!
//! A frame's time is its thread's own CPU time ([`Meter`]), so a machine
//! busy with other work doesn't inflate it; a cell filmed, whose frames
//! also paint on the GPU, falls back to the wall clock.
//!
//! Two budgets make it a gate:
//!
//! - With `MOTION_GATE_BUDGET` set (`just rune-motion` sets it), a phone
//!   cell whose slowest frame takes longer than two of those frames fails
//!   the gate, unless an [`Allowance`] says why it may and how far.
//! - `MOTION_GATE_TIMES=strict` (`just rune-motion-budget`) runs cells one
//!   at a time, so no cell's frames wait on another's, and a desktop cell
//!   whose p95 frame runs past the budget, or with more than one in
//!   [`SLOW_ONE_IN`] of its frames past twice it, fails the run. A desktop
//!   cell that is slower by design says why in [`OVERRIDES`].
//!
//! Read it from an optimized build: the ordinary test build runs this
//! crate at opt-level 0, so `just rune-motion-budget` builds the gate
//! under its own `motion-budget` profile (`Cargo.toml`), optimized and
//! without debug assertions, as a release build runs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use rune::motion_gate::{Recording, Run};

use crate::desk::Desk;

/// A 120 Hz frame, in milliseconds.
const BUDGET: f32 = 1000.0 / 120.0;
/// The most a phone cell's frame may take: two frames at 120 Hz, the one
/// a page's first mount may borrow and no more.
const LIMIT: f32 = 2.0 * BUDGET;
/// One in this many of a desktop cell's frames may run past twice
/// [`BUDGET`] (2%): a dropped frame now and then, never a stutter.
const SLOW_ONE_IN: usize = 50;

/// A phone cell whose slowest frame may pass [`LIMIT`], up to `max`, and
/// why. Lower `max` as the cost comes down; never raise it to pass.
pub(super) struct Allowance {
    pub cell: &'static str,
    pub max: f32,
    pub why: &'static str,
}

const ALLOWANCES: &[Allowance] = &[Allowance {
    cell: "phone/crowded-sessions-tap",
    max: 21.0,
    why: "Back opens Sessions on 44 sessions of four panes at once, every row \
          mounting in that one frame; with the merged lanes' row names, menus \
          and alerts the debug build's mount measures 15 to 20.5 ms, so it \
          passed the 16.7 ms limit one run in two",
}];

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
/// Each cell over its budget this run, as a line naming it, for
/// [`verdict`].
static OVER: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether the desktop frame budget is a gate this run
/// (`MOTION_GATE_TIMES=strict`).
fn strict() -> bool {
    std::env::var("MOTION_GATE_TIMES").is_ok_and(|mode| mode.trim() == "strict")
}

/// Play `scenario` as `cell`, alone when the budget is strict, report its
/// frame times, and note it when it is over the budget this run holds it
/// to.
pub(super) fn timed(cell: &str, scenario: fn() -> Recording) -> Recording {
    let strict = strict();
    let alone = strict.then(|| SERIAL.lock().unwrap_or_else(PoisonError::into_inner));
    let rec = scenario();
    drop(alone);
    let ms = &rec.frame_cpu_ms;
    let breach = strict.then(|| breach(cell, ms)).flatten();
    report(cell, &rec, breach.as_deref());
    let mut over = OVER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(why) = breach {
        over.push(format!("over budget: {cell}: {why}"));
    }
    if std::env::var_os("MOTION_GATE_BUDGET").is_some()
        && let Some(why) = over_budget(cell, ms, ALLOWANCES)
    {
        over.push(why);
    }
    drop(over);
    rec
}

/// Fail the gate on the cells over their budget, each named in the gate's
/// report.
pub(super) fn verdict() {
    let over = std::mem::take(&mut *OVER.lock().unwrap_or_else(PoisonError::into_inner));
    if over.is_empty() {
        return;
    }
    let text = over.join("\n") + "\n";
    append("", &text);
    panic!("frames over budget:\n{text}");
}

/// Print `rec`'s frame times under `cell`, when asked for: beside the
/// gate's report (`MOTION_GATE_OUT`, as `just rune-motion` reads it) with
/// `.times` added, else to stderr. `breach` is why it failed its budget.
fn report(cell: &str, rec: &Recording, breach: Option<&str>) {
    use std::fmt::Write as _;
    if std::env::var_os("MOTION_GATE_TIMES").is_none() {
        return;
    }
    let mut text = line(cell, &rec.frame_cpu_ms);
    if let Some(why) = breach {
        let _ = write!(text, "  OVER BUDGET: {why}");
    }
    text.push('\n');
    append(".times", &text);
}

/// `text` appended to the gate's report with `suffix`, else to stderr.
fn append(suffix: &str, text: &str) {
    use std::io::Write as _;
    let Some(out) = std::env::var_os("MOTION_GATE_OUT") else {
        let _ = std::io::stderr().write_all(text.as_bytes());
        return;
    };
    let mut path = std::path::PathBuf::from(out).into_os_string();
    path.push(suffix);
    // Cells run in parallel: one short append each.
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(mut file) = file {
        let _ = file.write_all(text.as_bytes());
    }
}

/// Why `cell`'s slowest frame is over its budget, if it is: only phone
/// cells have one.
fn over_budget(cell: &str, ms: &[f32], allowances: &[Allowance]) -> Option<String> {
    if !cell.starts_with("phone/") {
        return None;
    }
    let allowed = allowances.iter().find(|a| a.cell == cell);
    let limit = allowed.map_or(LIMIT, |a| a.max);
    let (at, worst) = (ms.iter().enumerate()).max_by(|a, b| a.1.total_cmp(b.1))?;
    (*worst > limit).then(|| {
        format!("over budget: {cell} frame {at} took {worst:.2} ms, more than {limit:.2} ms")
    })
}

/// Why desktop `cell`'s frames `ms` miss its budget, if they do. The
/// phone's cells are held by [`over_budget`] instead: their frames build a
/// touch form the desktop's budget was not set for.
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

/// Each recorded frame's own thread CPU time. Rune times a frame on the
/// wall clock, which a loaded machine stretches; the stage marks the
/// thread's clock just before each frame and reads it just after, before
/// the recording samples the frame.
#[derive(Clone, Default)]
pub(super) struct Meter {
    mark: Rc<Cell<Option<rune::ThreadCpuMark>>>,
    ms: Rc<RefCell<Vec<Option<f32>>>>,
}

impl Meter {
    /// Read each frame of `run` as it is drawn, before it is sampled.
    pub(super) fn start(run: &mut Run<Desk>) -> Self {
        let meter = Self::default();
        let (mark, ms) = (Rc::clone(&meter.mark), Rc::clone(&meter.ms));
        run.pixels(move |_| {
            let cpu = mark.take().and_then(rune::thread_cpu_since);
            #[allow(clippy::cast_possible_truncation, reason = "milliseconds of one frame")]
            ms.borrow_mut().push(cpu.map(|ns| (ns / 1e6) as f32));
            None
        });
        meter
    }

    /// The next frame starts now.
    pub(super) fn mark(&self) {
        self.mark.set(rune::thread_cpu_mark());
    }

    /// `rec`'s frame times as CPU time, when every frame was read so.
    pub(super) fn apply(&self, rec: &mut Recording) {
        let ms = self.ms.borrow();
        let all: Option<Vec<f32>> = ms.iter().copied().collect();
        if let Some(all) = all.filter(|all| all.len() == rec.frame_cpu_ms.len()) {
            rec.frame_cpu_ms = all;
        }
    }
}

#[test]
fn a_line_names_the_quantiles_and_the_frames_over_budget() {
    let ms = [1.0, 2.0, 3.0, 4.0, 20.0];
    let text = line("phone/x", &ms);
    assert!(text.contains("p50   3.00"), "{text}");
    assert!(text.contains("max  20.00"), "{text}");
    assert!(text.contains("over budget   1/5"), "{text}");
}

#[test]
fn a_phone_cell_fails_past_two_frames_unless_allowed_and_others_never() {
    let fast = [1.0, 16.0, 2.0];
    let slow = [1.0, 21.5, 2.0];
    assert_eq!(over_budget("phone/x", &fast, &[]), None);
    let over = over_budget("phone/x", &slow, &[]).expect("over two frames");
    assert!(over.contains("phone/x frame 1 took 21.50 ms"), "{over}");
    assert_eq!(
        over_budget("sidebar/x", &slow, &[]),
        None,
        "only phone cells"
    );
    let allowed = Allowance {
        cell: "phone/x",
        max: 25.0,
        why: "a test",
    };
    assert_eq!(over_budget("phone/x", &slow, &[allowed]), None);
    let tight = Allowance {
        cell: "phone/x",
        max: 20.0,
        why: "a test",
    };
    assert!(over_budget("phone/x", &slow, &[tight]).is_some());
    assert_eq!(over_budget("phone/x", &[], &[]), None, "no frames");
}

#[test]
fn every_allowance_is_a_phone_cell_with_a_reason_above_the_limit() {
    for a in ALLOWANCES {
        assert!(
            a.cell.starts_with("phone/") && !a.why.is_empty() && a.max > LIMIT,
            "{}",
            a.cell
        );
    }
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
