//! `run --ssh DESTINATION -- COMMAND`: one command on another computer.

use std::io::Read as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitCode;

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers, fails};
use crate::commands::enroll;
use crate::commands::json_err::codes;
use crate::exit_codes::EXIT_FAILURE;

/// As much is given to the command. It is written before anything of the command
/// is read, so it has to fit in a pipe.
const GIVEN: u64 = 64 * 1024;

/// As much is kept of each output.
const KEPT: usize = 1024 * 1024;

pub(super) fn run(mut words: Words, _: Secrets) -> Result<ExitCode, String> {
    let destination = words.needs("--ssh")?;
    let command = words.one("one command behind `--`")?;
    if destination.starts_with('-') {
        return Err("`--ssh` needs a computer".to_owned());
    }
    if let Err(why) = phux_dial::network::ssh() {
        return Ok(fails(codes::PERMISSION_DENIED, &why.to_string(), "", 2));
    }
    let mut given = Vec::new();
    let read = std::io::stdin().take(GIVEN + 1).read_to_end(&mut given);
    read.map_err(|why| format!("what the command reads can't be read: {why}"))?;
    if given.len() as u64 > GIVEN {
        return Err("what the command reads is too long".to_owned());
    }
    enroll::login(&destination);
    Ok(
        match enroll::ssh_run_with_stdin(&destination, &[&command], &given) {
            Ok(done) => answers(&json!({
                "code": done.status.code(),
                "signal": done.status.signal(),
                "stdout": kept(&done.stdout),
                "stderr": kept(&done.stderr),
            })),
            Err(why) => fails(codes::TRANSPORT, &why, "", EXIT_FAILURE),
        },
    )
}

fn kept(output: &str) -> &str {
    &output[..output.floor_char_boundary(KEPT)]
}
