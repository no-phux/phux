//! The stand-in creators as programs: lines on their standard input and
//! output, and everything they must remember in the file they are given.
//!
//! They save before they speak, so they may be killed at any moment.

use std::fs::{OpenOptions, Permissions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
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
        run(
            &path,
            timer,
            first,
            Timer::hear,
            Timer::saved,
            Timer::redials,
        )
    } else {
        let mut campfire = StandIn::load(&saved);
        let first = campfire.connect();
        run(
            &path,
            campfire,
            first,
            StandIn::hear,
            StandIn::saved,
            StandIn::redials,
        )
    };
    ran.map_or(ExitCode::FAILURE, |()| ExitCode::SUCCESS)
}

fn run<P>(
    path: &Path,
    mut program: P,
    first: Vec<String>,
    hear: fn(&mut P, &str) -> Vec<String>,
    saved: fn(&P) -> String,
    redials: fn(&P) -> bool,
) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    let mut lines = first;
    loop {
        // Its proof is in there, and that is a password.
        let new = path.with_extension("new");
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(saved(&program).as_bytes())?;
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
        if !redials(&program) {
            writeln!(
                std::io::stderr(),
                "Another copy of this program has taken over. If that was not you, \
                 stop it and start this one again."
            )?;
            return Ok(());
        }
    }
}
