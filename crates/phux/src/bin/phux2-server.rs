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
    let Some((dir, name)) = read(std::env::args_os().skip(1)) else {
        say(format_args!("{USAGE}"));
        return ExitCode::from(2);
    };
    match phux_server::server2::run(dir, name, Arc::new(phux_terminal::TerminalEngine)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(format_args!("phux2-server: {error}"));
            ExitCode::FAILURE
        }
    }
}
