//! The qualification lane's ordinary parent pane: a raw-byte sink.
//!
//! It is only reachable from `xtask ios qualify-sink` and only the lane starts
//! it. A non-platform binary is deliberate: macOS hides the environment of
//! platform programs, and the phux server reads this pane's environment to
//! find the agent's service registration.

use std::fs::File;
use std::io::{IsTerminal as _, Read as _, Write as _};

use anyhow::{Context as _, Result};
use nix::sys::termios::{self, SetArg};

#[expect(
    clippy::significant_drop_tightening,
    reason = "the raw sink reads its locked stdin until the pane closes"
)]
pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let path = args
        .into_iter()
        .next()
        .context("usage: cargo xtask ios qualify-sink LOG")?;
    if std::io::stdin().is_terminal() {
        let stdin = std::io::stdin();
        let mut term = termios::tcgetattr(&stdin).context("read the sink terminal")?;
        termios::cfmakeraw(&mut term);
        termios::tcsetattr(&stdin, SetArg::TCSANOW, &term).context("make the sink raw")?;
    }
    println!("RUNE-IOS-QUALIFY-SINK-READY");
    let mut log = File::create(path)?;
    let mut stdin = std::io::stdin().lock();
    let mut buffer = [0u8; 4096];
    loop {
        let count = stdin.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        log.write_all(&buffer[..count])?;
    }
    Ok(0)
}
