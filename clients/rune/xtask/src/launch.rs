//! How long Rune takes from launch to an interactive terminal, gated.
//!
//! ```text
//! cargo xtask launch BINARY PHUX [RUNS] [OUT_DIR]
//! ```
//!
//! Starts a same-source server (PHUX, a dev build) on a temp socket with a
//! fixture session, then launches BINARY (an optimized `phux-rune`)
//! headless against it RUNS times (10 by default), each run typing into
//! the restored terminal from the start. Each run writes its launch marks
//! (`RUNE_LAUNCH_JSON`, `src/perf/launch.rs`); this prints each mark's
//! median, writes them as `launch.json` into `OUT_DIR`, and fails when a
//! median runs more than [`SLACK`] past its budget in `launch-budget.toml`.
//! The first run is the cold one (a server that has served nothing yet);
//! the rest are warm.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde::Deserialize;

use crate::cli::Exit;
use crate::isolated::{Clean, Owned, absolute, cat, is_socket, logged, poll};

const USAGE: &str = "usage: cargo xtask launch BINARY PHUX [RUNS] [OUT_DIR]";
const SESSION: &str = "rune-launch";
/// The marks, in the order a launch reaches them.
const MARKS: [&str; 4] = [
    "window_shown",
    "chrome_frame",
    "first_terminal_frame",
    "first_key_echo",
];
/// How far past its budget a median may run before the gate fails.
const SLACK: f64 = 1.2;

/// `launch-budget.toml`: milliseconds per mark, warm and cold.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    warm: BTreeMap<String, f64>,
    cold: BTreeMap<String, f64>,
}

fn fail(message: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(format!("launch: {message}"))
}

/// The median of `values`, if there are any.
fn median(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(values[n / 2]),
        _ => Some(f64::midpoint(values[n / 2 - 1], values[n / 2])),
    }
}

/// Each mark's median over `runs`, in [`MARKS`] order; a mark no run
/// reached is left out.
fn medians(runs: &[BTreeMap<String, f64>]) -> BTreeMap<String, f64> {
    MARKS
        .iter()
        .filter_map(|&mark| {
            let mut values: Vec<f64> = runs.iter().filter_map(|r| r.get(mark).copied()).collect();
            median(&mut values).map(|m| (mark.to_owned(), m))
        })
        .collect()
}

/// Each budgeted mark `measured` past its budget by more than [`SLACK`],
/// as a line naming it; a budgeted mark not measured at all is one too.
fn breaches(
    kind: &str,
    measured: &BTreeMap<String, f64>,
    budget: &BTreeMap<String, f64>,
) -> Vec<String> {
    budget
        .iter()
        .filter_map(|(mark, &limit)| match measured.get(mark) {
            None => Some(format!("{kind} {mark}: never reached")),
            Some(&ms) if ms > limit * SLACK => Some(format!(
                "{kind} {mark}: {ms:.0} ms, past its {limit:.0} ms budget by more than {:.0}%",
                (SLACK - 1.0) * 100.0
            )),
            Some(_) => None,
        })
        .collect()
}

struct Launch<'a> {
    binary: PathBuf,
    phux: PathBuf,
    scratch: &'a Path,
    clean: Clean,
}

impl Launch<'_> {
    fn s(&self, name: &str) -> PathBuf {
        self.scratch.join(name)
    }

    fn server(&self, socket: &Path) -> Result<Owned> {
        let mut command = self.clean.command(&[self.phux.display().to_string()]);
        command
            .arg("--socket")
            .arg(socket)
            .args(["server", "--session", SESSION]);
        let log = self.s("server.log");
        logged(&mut command, &log)?;
        let mut server = Owned::spawn(command)?;
        let listening = poll(
            150,
            Duration::from_millis(100),
            || is_socket(socket),
            || {
                if server.alive() {
                    Ok(())
                } else {
                    Err(fail(format!("the server exited: {}", cat(&log))))
                }
            },
        )?;
        if !listening {
            return Err(fail("the server never listened"));
        }
        Ok(server)
    }

    /// One headless launch: its marks.
    fn run(&self, socket: &Path, index: usize) -> Result<BTreeMap<String, f64>> {
        let marks = self.s(&format!("run-{index}.json"));
        let script = self.s("type.json");
        // A key every 50 ms from the start: the window refuses them until
        // the terminal takes input, so the first echo is the first moment
        // a person typing could see one.
        let keys = "x".repeat(60);
        let typing = serde_json::json!([{"t": 0.0, "type": "type", "text": keys, "every": 0.05}]);
        std::fs::write(&script, typing.to_string())?;
        let clean = self
            .clean
            .with(&[("RUNE_LAUNCH_JSON", marks.display().to_string())]);
        let mut command = clean.command(&[self.binary.display().to_string()]);
        command
            .arg("--socket")
            .arg(socket)
            .args(["--session", SESSION, "--snap"])
            .arg(self.s(&format!("run-{index}.png")))
            .arg("--script")
            .arg(&script)
            .args(["--realtime", "--at", "3", "--size", "1100x720"]);
        let log = self.s(&format!("run-{index}.log"));
        logged(&mut command, &log)?;
        let status = command.status()?;
        if !status.success() {
            return Err(fail(format!(
                "run {index} failed ({status}): {}",
                cat(&log)
            )));
        }
        let text = std::fs::read_to_string(&marks)
            .map_err(|e| fail(format!("run {index} wrote no marks ({e}): {}", cat(&log))))?;
        Ok(serde_json::from_str(&text)?)
    }
}

fn row(kind: &str, measured: &BTreeMap<String, f64>, budget: &BTreeMap<String, f64>) {
    for mark in MARKS {
        let ms = measured
            .get(mark)
            .map_or_else(|| "     -".to_owned(), |ms| format!("{ms:6.0}"));
        let limit = budget
            .get(mark)
            .map_or_else(String::new, |b| format!("  budget {b:.0} ms"));
        println!("launch {kind}  {mark:<22}{ms} ms{limit}");
    }
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    let [binary, phux, rest @ ..] = args else {
        return Err(anyhow!(USAGE));
    };
    let runs: usize = rest.first().map_or(Ok(10), |n| n.parse())?;
    if runs < 2 {
        return Err(fail("RUNS is at least 2: one cold run, then warm ones"));
    }
    let out = rest.get(1).map(PathBuf::from);
    let budget: Budget = toml::from_str(&std::fs::read_to_string(
        crate::paths::repo().join("clients/rune/launch-budget.toml"),
    )?)?;
    // Under /tmp: a Unix socket path has to stay short.
    let scratch = tempfile::Builder::new()
        .prefix("rune-launch.")
        .tempdir_in("/tmp")?;
    let root = scratch.path();
    for dir in ["home", "prefs"] {
        std::fs::create_dir_all(root.join(dir))?;
    }
    let clean = Clean::new(&[
        ("HOME", root.join("home").display().to_string()),
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("SHELL", "/bin/sh".to_owned()),
        ("TERM", "dumb".to_owned()),
        ("TMPDIR", root.display().to_string()),
        ("PHUX_PROFILE", "rune-launch".to_owned()),
        ("RUNE_PREFS_DIR", root.join("prefs").display().to_string()),
    ]);
    let launch = Launch {
        binary: absolute(binary)?,
        phux: absolute(phux)?,
        scratch: root,
        clean,
    };
    let socket = launch.s("s");
    let _server = launch.server(&socket)?;
    let measured: Vec<_> = (0..runs)
        .map(|i| launch.run(&socket, i))
        .collect::<Result<_>>()?;
    let cold = medians(&measured[..1]);
    let warm = medians(&measured[1..]);
    row("cold", &cold, &budget.cold);
    row("warm", &warm, &budget.warm);
    if let Some(out) = out {
        std::fs::create_dir_all(&out)?;
        let report = serde_json::json!({ "runs": runs, "cold": cold, "warm": warm });
        std::fs::write(out.join("launch.json"), format!("{report:#}\n"))?;
    }
    let mut over = breaches("cold", &cold, &budget.cold);
    over.extend(breaches("warm", &warm, &budget.warm));
    for line in &over {
        eprintln!("launch: {line}");
    }
    if over.is_empty() {
        Ok(0)
    } else {
        Err(Exit(1).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }

    #[test]
    fn medians_skip_a_mark_no_run_reached() {
        let runs = [
            marks(&[("window_shown", 10.0), ("first_terminal_frame", 300.0)]),
            marks(&[("window_shown", 30.0), ("first_terminal_frame", 100.0)]),
            marks(&[("window_shown", 20.0), ("first_terminal_frame", 200.0)]),
        ];
        let got = medians(&runs);
        assert_eq!(
            got,
            marks(&[("window_shown", 20.0), ("first_terminal_frame", 200.0)])
        );
        assert_eq!(median(&mut [1.0, 4.0]), Some(2.5));
    }

    #[test]
    fn a_median_past_its_budget_by_more_than_the_slack_breaks_it() {
        let budget = marks(&[("first_terminal_frame", 400.0)]);
        let within = marks(&[("first_terminal_frame", 470.0)]);
        assert!(breaches("warm", &within, &budget).is_empty());
        let past = marks(&[("first_terminal_frame", 490.0)]);
        let lines = breaches("warm", &past, &budget);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].contains("first_terminal_frame: 490 ms"),
            "{lines:?}"
        );
        let never = breaches("warm", &marks(&[]), &budget);
        assert!(never[0].contains("never reached"), "{never:?}");
    }

    /// The checked-in budget parses and names only marks a launch makes.
    #[test]
    fn the_budget_file_names_known_marks() {
        let text =
            std::fs::read_to_string(crate::paths::repo().join("clients/rune/launch-budget.toml"))
                .expect("the budget file");
        let budget: Budget = toml::from_str(&text).expect("it parses");
        for mark in budget.warm.keys().chain(budget.cold.keys()) {
            assert!(MARKS.contains(&mark.as_str()), "{mark}");
        }
        assert!(budget.warm.contains_key("first_terminal_frame"));
        assert!(budget.cold.contains_key("first_terminal_frame"));
    }
}
