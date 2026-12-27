//! The unfinished 2.0 server, `phux2-server --dir DIR [--name NAME]`.
//!
//! No release builds it, and it refuses every directory where a 1.x phux
//! keeps its state. What it is made of is in [`phux_server::server2`].

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use phux_server::server2::{Again, SOCKET};

const USAGE: &str = "usage: phux2-server --dir DIR [--name NAME]";

fn read(mut args: impl Iterator<Item = OsString>) -> Option<(PathBuf, String)> {
    let (mut dir, mut name) = (None, None);
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--dir" => dir = Some(PathBuf::from(args.next()?)),
            "--name" => name = Some(args.next()?.into_string().ok()?),
            _ => return None,
        }
    }
    Some((dir?, name.unwrap_or_else(|| "phux2".to_owned())))
}

/// Say on stderr why it did not start. Nobody may be there to read it.
fn say(why: std::fmt::Arguments<'_>) {
    drop(writeln!(std::io::stderr(), "{why}"));
}

fn main() -> ExitCode {
    // What a server asks the program that is to take its place, what stands in
    // for a shell while a program goes on in it, and what it starts itself.
    let mut args = std::env::args_os();
    if args.nth(1).is_some_and(|arg| {
        [
            "--version",
            "config",
            "creator",
            "mission",
            "resume-then-shell",
        ]
        .iter()
        .any(|own| arg == *own)
    }) {
        return phux::run();
    }
    let again = match Again::of_this_process() {
        Ok(again) => again,
        Err(why) => {
            say(format_args!("phux2-server: {why}"));
            return ExitCode::from(2);
        }
    };
    let Some((dir, name)) = read(again.args()) else {
        say(format_args!("{USAGE}"));
        return ExitCode::from(2);
    };
    let boards = phux::mission_boards(&dir.join(SOCKET));
    match phux_server::server2::run(
        dir,
        name,
        Arc::new(phux_terminal::TerminalEngine),
        again,
        vec![Arc::new(phux_share::Shares::default()), boards],
        phux::programs(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(format_args!("phux2-server: {error}"));
            ExitCode::FAILURE
        }
    }
}
