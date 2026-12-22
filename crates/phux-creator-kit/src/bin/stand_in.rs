//! The stand-in creators as programs: lines on their standard input and
//! output, and everything they must remember in the file they are given.
//!
//! They save before they speak, so they may be killed at any moment.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_creator_kit::stand_in::{StandIn, Timer};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(which), Some(path)) = (args.next(), args.next().map(PathBuf::from)) else {
        return ExitCode::from(2);
    };
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    let ran = if which == "timer" {
        let mut timer = Timer::load(&saved);
        let first = timer.connect();
        run(&path, timer, first, Timer::hear, Timer::saved)
    } else {
        let mut campfire = StandIn::load(&saved);
        let first = campfire.connect();
        run(&path, campfire, first, StandIn::hear, StandIn::saved)
    };
    ran.map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS)
}

fn run<P>(
    path: &Path,
    mut program: P,
    first: Vec<String>,
    hear: fn(&mut P, &str) -> Vec<String>,
    saved: fn(&P) -> String,
) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    let mut lines = first;
    loop {
        let new = path.with_extension("new");
        std::fs::write(&new, saved(&program))?;
        std::fs::rename(&new, path)?;
        for line in lines {
            writeln!(out, "{line}")?;
        }
        out.flush()?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Ok(());
        }
        lines = hear(&mut program, &line);
    }
}
