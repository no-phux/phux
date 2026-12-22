//! The stand-in creator as a program: lines on its standard input and
//! output, and everything it must remember in the file it is given.
//!
//! It saves before it speaks, so it may be killed at any moment.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_creator_kit::stand_in::StandIn;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        return ExitCode::from(2);
    };
    match run(&path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn run(path: &Path) -> std::io::Result<()> {
    let mut service = StandIn::load(&std::fs::read_to_string(path).unwrap_or_default());
    let mut out = std::io::stdout().lock();
    let mut lines = service.connect();
    loop {
        let new = path.with_extension("new");
        std::fs::write(&new, service.saved())?;
        std::fs::rename(&new, path)?;
        for line in lines {
            writeln!(out, "{line}")?;
        }
        out.flush()?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Ok(());
        }
        lines = service.hear(&line);
    }
}
