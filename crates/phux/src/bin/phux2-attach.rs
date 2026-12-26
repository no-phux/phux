//! The unfinished 2.0 terminal UI, `phux2-attach --dir DIR [--session NAME]
//! [--wait SECONDS]`.
//!
//! `DIR` is that of a running `phux2-server`. The session is made, with a
//! shell in it, if there is none by that name. The keys are those of the
//! person's own 1.x config, as far as this can do what they say. A server that goes away is waited for, half a
//! minute if `--wait` does not say otherwise. No release builds it. What it
//! is made of is in [`phux_tui::attach::driver::blocks`].

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use phux_server::server2::SOCKET;
use phux_tui::attach::driver::blocks::{Left, run};

const USAGE: &str = "usage: phux2-attach --dir DIR [--session NAME] [--wait SECONDS]";

struct Args {
    dir: PathBuf,
    session: String,
    wait: Duration,
}

fn read(mut args: impl Iterator<Item = OsString>) -> Option<Args> {
    let (mut dir, mut session, mut wait) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--dir" => dir = Some(PathBuf::from(args.next()?)),
            "--session" => session = Some(args.next()?.into_string().ok()?),
            "--wait" => wait = Some(args.next()?.to_str()?.parse().ok()?),
            _ => return None,
        }
    }
    Some(Args {
        dir: dir?,
        session: session.unwrap_or_else(|| "main".to_owned()),
        wait: Duration::from_secs(wait.unwrap_or(30)),
    })
}

/// Say something under what was on screen. If nobody can read it, so be it.
fn say(text: std::fmt::Arguments<'_>) {
    let _unread = writeln!(io::stderr(), "phux2-attach: {text}");
}

fn main() -> ExitCode {
    let Some(Args { dir, session, wait }) = read(std::env::args_os().skip(1)) else {
        say(format_args!("{USAGE}"));
        return ExitCode::from(2);
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let left = match runtime {
        Ok(runtime) => {
            let left = runtime.block_on(run(&dir.join(SOCKET), &session, wait));
            // A read of the terminal may still wait for a key.
            runtime.shutdown_background();
            left.map_err(|why| why.to_string())
        }
        Err(why) => Err(why.to_string()),
    };
    match left {
        Ok(Left::Detached) => say(format_args!("detached from {session}; it goes on")),
        Ok(Left::Empty) => say(format_args!("nothing is left in {session}")),
        Ok(Left::Ended) => say(format_args!("{session} has ended")),
        Ok(Left::Told) => {}
        Ok(Left::NoServer) => {
            let dir = dir.display();
            say(format_args!(
                "no 2.0 server answers in {dir}. Start one with phux2-server --dir {dir}"
            ));
            return ExitCode::FAILURE;
        }
        Ok(Left::Away) => {
            say(format_args!(
                "the server is away. The tabs and panes of {session} are kept: start the server and attach again"
            ));
            return ExitCode::FAILURE;
        }
        Err(why) => {
            say(format_args!("{why}"));
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
