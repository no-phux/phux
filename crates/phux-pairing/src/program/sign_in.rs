//! `sign-in --ssh`, `sign-in --remote` and `start`: what a person is there for, on
//! the terminal where ssh may ask.

use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitCode, Stdio};

use serde_json::json;

use super::words::Words;
use super::{Secrets, answers};
use crate::commands::cli_runtime;
use crate::commands::meeting::{Meeting, Met};
use crate::commands::remote_target::{
    Bootstrap, Stopped, find_entry, parse_target, promote_direct_route, resolve,
};
use crate::output::error_block;

fn meeting(mut words: Words) -> Result<Meeting, String> {
    let meeting = Meeting {
        destination: words.needs("--ssh")?,
        remote_phux: words
            .value("--remote-phux")?
            .unwrap_or_else(|| "phux".to_owned()),
        udp_ports: words.value("--udp-ports")?,
        identity: None,
    };
    words.end()?;
    Ok(meeting)
}

/// Have the computer open a listener for one attach. The answer has its token.
pub(super) fn over_ssh(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let meeting = meeting(words)?;
    let met = meeting
        .preflight()
        .and_then(|()| cli_runtime())
        .and_then(|runtime| meeting.meet(&runtime));
    Ok(match met {
        Ok(Met::Direct { at, report, .. }) => answers(&json!({
            "way": "quic",
            "at": at,
            "cert_fingerprint": report.cert_fingerprint,
            "token": report.token,
        })),
        Ok(Met::OverSsh { why, is_old_news }) => {
            if is_old_news {
                behind(&meeting);
            }
            answers(&json!({"way": "ssh", "why": why}))
        }
        Err(code) => code,
    })
}

/// Ask for a later attach whether UDP gets there again. That takes longer than
/// this one has, so it is for a process that outlives this.
fn behind(meeting: &Meeting) {
    let Ok(edge) = std::env::current_exe() else {
        return;
    };
    let mut asks = Command::new(edge);
    asks.args(["looks-again", "--ssh", &meeting.destination]);
    asks.args(["--remote-phux", &meeting.remote_phux]);
    if let Some(ports) = &meeting.udp_ports {
        asks.args(["--udp-ports", ports]);
    }
    // No key of the terminal ends it.
    asks.process_group(0);
    asks.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    drop(asks.spawn());
}

/// What [`behind`] starts. Nobody hears it.
pub(super) fn looks_again(words: Words, _: Secrets) -> Result<ExitCode, String> {
    meeting(words)?.looks_again();
    Ok(ExitCode::SUCCESS)
}

/// Add a computer with a link, or over ssh once the person agreed. The answer is
/// what it is called from now on.
pub(super) fn adds(mut words: Words, Secrets { code, .. }: Secrets) -> Result<ExitCode, String> {
    let computer = words.needs("--remote")?;
    let bootstrap = if words.is("--no-enroll") {
        Bootstrap::Never
    } else {
        Bootstrap::Auto
    };
    words.end()?;
    let target = parse_target(&computer)?;
    let code = code.as_deref();
    let was_there = code.is_none() && find_entry(&target).is_some();
    let entry = match resolve(&target, code, bootstrap) {
        Ok(entry) => entry,
        Err(why) => {
            error_block(why.report.lines());
            return Ok(ExitCode::from(why.exit));
        }
    };
    // A link has the QUIC route beside its address, which is the better one
    // where it answers. Over ssh the direct routes were tried.
    let entry = if code.is_some() && !was_there {
        promote_direct_route(entry)
    } else {
        entry
    };
    match target.port {
        Some(port) => outln!("{}:{port}", entry.name),
        None => outln!("{}", entry.name),
    }
    Ok(ExitCode::SUCCESS)
}

/// Start the server of a computer that was added, as it is set up there.
pub(super) fn starts(words: Words, _: Secrets) -> Result<ExitCode, String> {
    let computer = words.one("a computer")?;
    let Some(stopped) = Stopped::named(&computer) else {
        error!(
            "{} is not a registered host",
            crate::output::quoted(&computer)
        );
        return Ok(ExitCode::FAILURE);
    };
    Ok(match stopped.starts() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            error!("{}", why.detail());
            ExitCode::from(why.exit_code())
        }
    })
}
