//! The unfinished 2.0 terminal UI, `phux2-attach --dir DIR [--session NAME]`.
//!
//! `DIR` is that of a running `phux2-server`. The session is made, with a
//! shell in it, if there is none by that name. `C-a d` detaches, `C-a n` and
//! `C-a p` change the tab, and `C-a` with an arrow changes the pane. No
//! release builds it. What it is made of is in
//! [`phux_tui::attach::driver::blocks`].

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use phux_server::server2::SOCKET;
use phux_tui::attach::driver::blocks::{Left, run};

const USAGE: &str = "usage: phux2-attach --dir DIR [--session NAME]";

fn read(mut args: impl Iterator<Item = OsString>) -> Option<(PathBuf, String)> {
    let (mut dir, mut session) = (None, None);
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--dir" => dir = Some(PathBuf::from(args.next()?)),
            "--session" => session = Some(args.next()?.into_string().ok()?),
            _ => return None,
        }
    }
    Some((dir?, session.unwrap_or_else(|| "main".to_owned())))
}

/// Say something under what was on screen. If nobody can read it, so be it.
fn say(text: std::fmt::Arguments<'_>) {
    let _unread = writeln!(io::stderr(), "phux2-attach: {text}");
}

fn main() -> ExitCode {
    let Some((dir, session)) = read(std::env::args_os().skip(1)) else {
        say(format_args!("{USAGE}"));
        return ExitCode::from(2);
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let left = match runtime {
        Ok(runtime) => {
            let left = runtime.block_on(run(&dir.join(SOCKET), &session));
            // A read of the terminal may still wait for a key.
            runtime.shutdown_background();
            left.map_err(|why| why.to_string())
        }
        Err(why) => Err(why.to_string()),
    };
    match left {
        Ok(Left::Detached) => say(format_args!("detached from {session}; it goes on")),
        Ok(Left::Empty) => say(format_args!("nothing is left in {session}")),
        Ok(Left::Told) => {}
        Err(why) => {
            say(format_args!("{why}"));
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
