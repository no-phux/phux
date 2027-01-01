//! `phux attach --ssh [USER@]HOST` — attach mosh-style over ssh.
//! ssh authenticates and gets out of the way; the session rides QUIC:
//!
//! 1. `ssh -T HOST phux bootstrap` starts the server if needed and opens a
//!    listener for this attach alone;
//! 2. its one JSON line names the port, the fingerprint to pin, and the token,
//!    delivered over authenticated ssh (not trust on first use);
//! 3. `ssh -G HOST` names the address ssh itself would connect to;
//! 4. a short probe tells filtered UDP from a slow host, then the pinned QUIC
//!    attach takes over.
//!
//! If UDP is filtered or the host cannot open a listener, the local client
//! attaches through `ssh HOST phux stdio-bridge` instead. If that cannot
//! attach either, it falls back to `ssh -t HOST phux attach` and says why;
//! ssh failing or no phux at all is reported instead.

use std::process::ExitCode;

use super::attach;
use super::meeting::{Meeting, Met};
use super::rec::RecordSpec;

/// Everything `phux attach --ssh` was invoked with.
pub(crate) struct SshAttach<'a> {
    pub(crate) meeting: Meeting,
    /// A session to attach to, or `None` for the most recent one.
    pub(crate) session: Option<String>,
    /// Recording spec for the attach that follows.
    pub(crate) rec: Option<&'a RecordSpec>,
}

/// Run `phux attach --ssh`.
pub(crate) fn run(args: SshAttach<'_>) -> ExitCode {
    let met = args
        .meeting
        .preflight()
        .and_then(|()| attach::interactive_tty_preflight())
        .and_then(|()| super::cli_runtime())
        .and_then(|rt| args.meeting.meet(&rt).map(|met| (rt, met)));
    match met {
        Ok((rt, Met::Direct { at, plan, .. })) => {
            info!("attaching over QUIC to {at}; ssh is out of the path");
            attach::remote::attach_quic_planned(&rt, *plan, &at, args.session, args.rec)
        }
        Ok((_, Met::OverSsh { why, is_old_news })) => {
            if is_old_news {
                let meeting = args.meeting.clone();
                std::thread::spawn(move || meeting.looks_again());
            }
            fall_back(&args, &why)
        }
        Err(code) => code,
    }
}

/// Say why the direct path is unavailable, then attach through ssh: the
/// local client over a stdio bridge, or the far TUI under `ssh -t` when the
/// bridge cannot attach (a far phux too old or too new for this one).
fn fall_back(args: &SshAttach<'_>, why: &str) -> ExitCode {
    warn!("{why}");
    warn!("attaching through ssh instead; it does not roam between networks");
    let stdio = attach::run_attach_stdio(
        &args.meeting.destination,
        &args.meeting.remote_phux,
        args.session.clone(),
        args.rec,
    );
    let err = match stdio {
        Ok(code) => return code,
        Err(err) => err,
    };
    warn!("the ssh bridge did not attach: {err}");
    warn!(
        "falling back to `ssh -t {} {} attach` (no local rendering)",
        args.meeting.destination, args.meeting.remote_phux
    );
    if args.rec.is_some() {
        warn!("--rec does not carry over ssh; run `phux --rec` on the host to record");
    }
    run_attach_over_ssh(
        &args.meeting.destination,
        &args.meeting.remote_phux,
        args.session.as_deref(),
    )
}

/// Replace this process with `ssh -t HOST REMOTE_PHUX attach [SESSION]`, so
/// the terminal, signals, and exit code belong to ssh directly.
fn run_attach_over_ssh(host: &str, remote_phux: &str, session: Option<&str>) -> ExitCode {
    use std::os::unix::process::CommandExt as _;

    let program = phux_client_runtime::connection::ssh_program();
    let mut command = std::process::Command::new(&program);
    command.args(phux_client_runtime::connection::ssh_control_options());
    command.arg("-t").arg(host).arg(remote_phux).arg("attach");
    // Who only looks does not type there because another way was taken.
    if attach::asks::role().is_viewer() {
        command.arg("--viewer");
    }
    if let Some(session) = session {
        command.arg(session);
    }

    // `exec` only returns on failure.
    let err = command.exec();
    error!("could not exec {}: {err}", program.to_string_lossy());
    ExitCode::FAILURE
}
