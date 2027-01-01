//! `phux pair --confirm`: hold the device's claim until the person compares
//! the code both screens show (`docs/remote.md#confirming-a-pairing`).
//!
//! The server holds the claim in the enrollment-tickets store; this side
//! reads it there and answers there, so no frame crosses the wire. The
//! bearer minted beside the ticket is held until the answer is yes.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_edge::workload::tickets::{self, Claim};

/// The answer must land before the server stops holding the claim.
const ANSWER_WINDOW: i64 = tickets::CONFIRM_WAIT.as_secs().cast_signed() - 5;

fn tickets_path() -> PathBuf {
    tickets::tickets_path(&phux_edge::workload::WorkloadPaths::from_env().registry)
}

/// Hold `bearer` and mark `ticket` as needing the person's approval.
pub(super) fn hold(tokens: &Path, ticket: &str, bearer: &str) -> Result<(), String> {
    phux_edge::auth::hold_credential(tokens, bearer, true).map_err(|err| err.to_string())?;
    tickets::require_confirmation(&tickets_path(), ticket, bearer).map_err(|err| err.to_string())
}

/// Answer the claim. An approval releases the bearer first, so the device's
/// first dial finds it live; whatever ends refused revokes it. `Ok(false)`
/// when the claim was already answered (the server's hold may have lapsed).
pub(crate) fn answer(
    path: &Path,
    tokens: &Path,
    claim: &Claim,
    approve: bool,
) -> Result<bool, String> {
    let bearer = &claim.bearer;
    if approve {
        phux_edge::auth::hold_credential(tokens, bearer, false).map_err(|err| err.to_string())?;
    }
    let answered =
        tickets::decide_claim(path, &claim.ticket, approve).map_err(|err| err.to_string())?;
    // Answered first elsewhere: that answer stands, so a late approval
    // must not revoke a bearer another terminal just released.
    let refused = if answered {
        !approve
    } else {
        tickets::claims(path)
            .map_err(|err| err.to_string())?
            .into_iter()
            .find(|held| held.ticket == claim.ticket)
            .and_then(|held| held.approved)
            != Some(true)
    };
    if refused {
        phux_edge::auth::revoke_credential(tokens, bearer).map_err(|err| err.to_string())?;
    }
    Ok(answered)
}

/// A claim still waiting for an answer, and within the window to give one.
pub(crate) fn open(claim: &Claim) -> bool {
    claim.approved.is_none()
        && jiff::Timestamp::now().as_second() - claim.claimed_at < ANSWER_WINDOW
}

/// After a `--confirm` mint is shown: wait for a device to claim `ticket`,
/// show its code, and ask. Another terminal may answer with
/// `phux pair confirm|reject CODE`.
pub(super) fn wait_and_ask(tokens: &Path, ticket: &tickets::MintedTicket) -> ExitCode {
    let path = tickets_path();
    let find = || {
        tickets::claims(&path)
            .ok()
            .and_then(|claims| claims.into_iter().find(|claim| claim.ticket == ticket.id))
    };
    outln!(
        "Waiting for a device to open the link (Ctrl-C stops waiting; `phux pair confirm CODE` still answers)..."
    );
    let claim = loop {
        if let Some(claim) = find() {
            break claim;
        }
        if jiff::Timestamp::now().as_second() >= ticket.expires_at {
            outln!("No device claimed the link before it expired.");
            return ExitCode::FAILURE;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    outln!();
    outln!(
        "A device is pairing. Its screen shows:  {}",
        spaced_code(&claim.code)
    );
    let interactive = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let answers = interactive.then(|| {
        out!("Does the device show the same code? [y/N] ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            let _ = send.send(matches!(line.trim(), "y" | "Y" | "yes" | "YES" | "Yes"));
        });
        receive
    });
    loop {
        let Some(current) = find() else {
            return ExitCode::FAILURE;
        };
        if let Some(approved) = current.approved {
            return said(approved);
        }
        if !open(&current) {
            // The server answers no once its hold lapses; make sure of it.
            let _ = answer(&path, tokens, &current, false);
            outln!();
            outln!("No answer in time: the claim was refused. Run `phux pair --confirm` again.");
            return ExitCode::FAILURE;
        }
        let typed = answers.as_ref().map_or_else(
            || {
                std::thread::sleep(Duration::from_millis(250));
                None
            },
            |answers| answers.recv_timeout(Duration::from_millis(250)).ok(),
        );
        if let Some(approve) = typed {
            match answer(&path, tokens, &current, approve) {
                Ok(true) => return said(approve),
                // Answered meanwhile: the next pass reads which way.
                Ok(false) => {}
                Err(err) => {
                    error!("pair: {err}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }
}

fn said(approved: bool) -> ExitCode {
    if approved {
        outln!("Approved: the device is paired.");
        ExitCode::SUCCESS
    } else {
        outln!("Refused: nothing was paired, and the link is spent.");
        ExitCode::FAILURE
    }
}

/// `123 456`, as both screens print it.
pub(crate) fn spaced_code(code: &str) -> String {
    match code.split_at_checked(3) {
        Some((head, tail)) => format!("{head} {tail}"),
        None => code.to_owned(),
    }
}

/// `phux pair confirm|reject CODE`.
pub(super) fn run_decide(tokens: &Path, code: &str, approve: bool, json: bool) -> ExitCode {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let refuse = |why: &str| super::paired_mode::refuse(json, why);
    let claims = match tickets::claims(&tickets_path()) {
        Ok(claims) => claims,
        Err(err) => return refuse(&err.to_string()),
    };
    let Some(claim) = claims
        .into_iter()
        .find(|claim| claim.code == code && open(claim))
    else {
        return refuse(&format!("no device is waiting with code {code}"));
    };
    match answer(&tickets_path(), tokens, &claim, approve) {
        Ok(true) if json => crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "operation": if approve { "confirm" } else { "reject" },
            "ticket": claim.ticket,
            "credential_id": claim.bearer,
        })),
        Ok(true) => {
            let _ = said(approve);
            ExitCode::SUCCESS
        }
        Ok(false) => refuse("that claim was already answered"),
        Err(err) => refuse(&err),
    }
}
