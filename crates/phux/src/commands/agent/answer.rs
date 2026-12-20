//! `phux agent answer`: reply to a pending agent question by validated
//! choice, not by blind keystroke.
//!
//! The bytes typed are always a string the asking agent published in its
//! ask, unless `--allow-unlisted` is passed. Refusals: no live ask
//! (`no_active_ask`, also when the pane's own shell has the foreground
//! again and is not reading a line, so the asker is gone), a different question than `--id` named
//! (`ask_stale`), and an ask with no id (`ask_unidentified`). The live ask is the pane's
//! title when that is one, else the question `phux ask` reported.
//!
//! Delivery is one acknowledged `APPLY_INPUT` batch of trusted paste + Enter
//! under a fresh CSPRNG operation id. The staleness gate prevents double
//! submission: a delivered answer retitles the pane, so a second answer
//! finds no live ask.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::agent::document::{AgentAnswerDocument, AnsweredAsk, V1};
use phux_client::agent_prompt::ApplyVerdict;
use phux_client::ask::{
    AskMarker, MAX_ANSWER_BYTES, QUESTION_CLOSED, asker_gone, deliver_answer, parse_ask_title,
    withdraw,
};
use phux_client::attach::connection::Connection;
use phux_client::read::Verb;
use phux_config::socket::default_socket_path;
use phux_protocol::ids::InputOperationId;

use crate::commands::json_err::{Refusal, codes};
use crate::commands::{json_err, parse_selector, resolve_target_for_input};

/// Confirm the pane is still asking the question `expected_id` names: the
/// one in its `title`, else the one `phux ask` `reported`. A title without an
/// id takes the id the same question was reported under.
fn live_ask(
    title: Option<&str>,
    reported: Option<AskMarker>,
    expected_id: &str,
) -> Result<AskMarker, Refusal> {
    let marker = match title.and_then(parse_ask_title) {
        Some(titled) if titled.is_identified() => Some(titled),
        Some(titled) => reported
            .filter(|ask| ask.question == titled.question)
            .or(Some(titled)),
        None => reported,
    };
    let Some(marker) = marker else {
        return Err(Refusal::new(
            codes::NO_ACTIVE_ASK,
            "the pane has no open question: no phux-ask title, and none from `phux ask`",
            "nothing was typed. `phux agent show` reads the pane's current state, and \
             `phux watch --json` reports the `asked` event when a question appears. If \
             you meant to type into the pane regardless, that is `phux send-keys`",
            crate::exit_codes::EXIT_USAGE,
        ));
    };
    if !marker.is_identified() {
        return Err(Refusal::new(
            codes::ASK_UNIDENTIFIED,
            format!(
                "the pane is asking '{}' but the ask carries no id, so an answer cannot \
                 be correlated to it",
                marker.question
            ),
            "nothing was typed; have the agent set `phux-ask[<id>]:<question>` (or report \
             it with `phux ask --id`)",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    if marker.id != expected_id {
        return Err(Refusal::new(
            codes::ASK_STALE,
            format!(
                "the pane has moved on: it is now asking '{}' (id '{}'), not the question \
                 you named (id '{expected_id}')",
                marker.question, marker.id
            ),
            "nothing was typed — answering a question the agent already passed would put \
             your answer into whatever is on screen now. Re-read the live ask and answer \
             that one",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    Ok(marker)
}

/// Which flag produced the answer, for the success document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnswerSource {
    /// `--choice N`, resolved through the live suggestion list.
    Choice,
    /// `--text T`, matched against the live suggestion list.
    Text,
    /// `--text T --allow-unlisted`, deliberately outside the list.
    Unlisted,
}

impl AnswerSource {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Choice => "choice",
            Self::Text => "text",
            Self::Unlisted => "unlisted",
        }
    }
}

/// Resolve the caller's flags against the **live** marker into the exact
/// string to type.
fn select_answer(
    marker: &AskMarker,
    choice: Option<usize>,
    text: Option<&str>,
    allow_unlisted: bool,
) -> Result<(String, AnswerSource), Refusal> {
    if let Some(index) = choice {
        if marker.suggestions.is_empty() {
            return Err(Refusal::new(
                codes::NO_SUGGESTIONS,
                format!(
                    "the ask '{}' published no suggestions, so there is no choice {index} \
                     to make",
                    marker.question
                ),
                "nothing was typed. Answer it with --text, which types exactly what you \
                 pass",
                crate::exit_codes::EXIT_USAGE,
            ));
        }
        let Some(suggestion) = marker.suggestion(index) else {
            return Err(Refusal::new(
                codes::CHOICE_OUT_OF_RANGE,
                format!(
                    "choice {index} is outside the ask's {} suggestion(s): {}",
                    marker.suggestions.len(),
                    numbered(&marker.suggestions)
                ),
                "nothing was typed. Choices are 1-based and resolve against the ask that \
                 is live right now",
                crate::exit_codes::EXIT_USAGE,
            ));
        };
        return validate_answer(suggestion).map(|answer| (answer, AnswerSource::Choice));
    }

    let Some(text) = text else {
        return Err(no_answer_refusal());
    };
    if marker.suggestions.is_empty() || marker.lists(text) {
        // An open ask (no published set) has nothing to validate against, so
        // free-form text is the only thing it *can* take.
        return validate_answer(text).map(|answer| (answer, AnswerSource::Text));
    }
    if allow_unlisted {
        return validate_answer(text).map(|answer| (answer, AnswerSource::Unlisted));
    }
    Err(Refusal::new(
        codes::UNLISTED_ANSWER,
        format!(
            "'{text}' is not one of the answers the agent offered: {}",
            numbered(&marker.suggestions)
        ),
        "nothing was typed. Answering with a string the agent published is what makes \
         this verb safer than send-keys. Use --choice N to pick one, or --allow-unlisted \
         if you have read the question and know free text is accepted",
        crate::exit_codes::EXIT_USAGE,
    ))
}

/// Neither `--choice` nor `--text`.
fn no_answer_refusal() -> Refusal {
    Refusal::new(
        codes::NO_ANSWER,
        "no answer given",
        "pass --choice N to send one of the ask's published suggestions, or --text T to \
         send exactly T",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// Reject an answer that cannot be typed safely. A line break becomes an
/// extra submission on a pane without bracketed paste, which no client can
/// observe, so it is refused outright.
fn validate_answer(answer: &str) -> Result<String, Refusal> {
    if answer.trim().is_empty() {
        return Err(Refusal::new(
            codes::INVALID_ANSWER,
            "the answer is empty",
            "nothing was typed. An empty answer submits a bare Enter, which is a \
             different act — send it with `phux send-keys TARGET Enter` if that is what \
             you mean",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    if answer.contains('\n') || answer.contains('\r') {
        return Err(Refusal::new(
            codes::INVALID_ANSWER,
            "the answer contains a line break",
            "nothing was typed; answer on one line",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    if answer.len() > MAX_ANSWER_BYTES {
        return Err(Refusal::new(
            codes::INVALID_ANSWER,
            format!(
                "the answer is {} bytes; the limit is {MAX_ANSWER_BYTES}",
                answer.len()
            ),
            "nothing was typed. An answer this long is prose — `phux agent prompt` is \
             the verb for prose",
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    Ok(answer.to_owned())
}

/// Render a suggestion list as `1) a  2) b`, for a diagnostic that has to tell
/// the caller what the valid choices actually were.
fn numbered(suggestions: &[String]) -> String {
    suggestions
        .iter()
        .enumerate()
        .map(|(index, suggestion)| format!("{}) {suggestion}", index.saturating_add(1)))
        .collect::<Vec<_>>()
        .join("  ")
}

/// Map the acknowledged-write verdict onto this verb's exit contract.
/// [`ApplyVerdict::Unknown`] (which absorbs unnamed codes) is the only outcome
/// where bytes may have reached the tty: exit 3 and not retryable. Every other
/// arm wrote nothing and is safe to resubmit.
fn refusal_for_verdict(verdict: ApplyVerdict, label: &str) -> Refusal {
    match verdict {
        // Handled by the caller; folded in so the mapping stays total.
        ApplyVerdict::Acked => Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{label}: internal error — a delivered answer read as a refusal"),
            "report this",
            crate::exit_codes::EXIT_FAILURE,
        ),
        ApplyVerdict::Unknown(message) => Refusal::new(
            codes::ANSWER_DELIVERY_UNKNOWN,
            format!("{label}: the answer's delivery could not be confirmed ({message})"),
            "do NOT retry: read the pane with `phux snapshot` and decide from what you see",
            crate::exit_codes::EXIT_PARTIAL_VIEW,
        ),
        ApplyVerdict::Busy(message) => Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{label}: the pane's acknowledged input is busy ({message})"),
            "nothing was typed; back off and run the same command again",
            crate::exit_codes::EXIT_FAILURE,
        ),
        ApplyVerdict::NotWritten(message) => Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{label}: nothing was typed ({message})"),
            "nothing reached the pane, so re-running this command is safe",
            crate::exit_codes::EXIT_FAILURE,
        ),
        ApplyVerdict::NotFound(message) => Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{label}: {message}"),
            "nothing was typed. The pane went away between resolving it and writing",
            crate::exit_codes::EXIT_FAILURE,
        ),
        ApplyVerdict::Refused(reason) => Refusal::new(
            codes::ANSWER_REFUSED,
            format!("{label}: the server refused the answer ({reason})"),
            "nothing was typed; retrying the identical command cannot change the answer",
            crate::exit_codes::EXIT_USAGE,
        ),
    }
}

/// `phux agent answer TARGET --id ID (--choice N | --text T)
/// [--allow-unlisted] [--json]`.
pub(super) fn run_agent_answer(
    target: &str,
    flags: &super::action_flags::AnswerFlags,
    socket: Option<PathBuf>,
) -> ExitCode {
    let (id, choice, text) = (flags.id.as_str(), flags.choice, flags.text.as_deref());
    let (allow_unlisted, json) = (flags.allow_unlisted, flags.json);
    // A usage mistake must not need a running server to diagnose.
    if choice.is_none() && text.is_none() {
        return no_answer_refusal().emit(json);
    }
    let selector = match parse_selector(Some(target), json) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);

    super::block_on(async move {
        let pane = match resolve_target_for_input(&socket_path, &selector, Verb::AgentAnswer).await
        {
            Ok(pane) => pane,
            Err(refusal) => return refusal.emit(json),
        };
        let label = phux_client::selector::format_terminal_id(&pane);
        if !pane.is_local() {
            return Refusal::new(
                json_err::codes::SATELLITE_TARGET,
                format!("{label} is on a federation satellite; answers are local-only"),
                "nothing was typed. Acknowledged input batches do not route across a \
                 hub; run `phux agent answer` on the satellite's own server",
                crate::exit_codes::EXIT_USAGE,
            )
            .emit(json);
        }

        let mut conn = match Connection::connect(&socket_path).await {
            Ok(conn) => conn,
            Err(err) => {
                return json_err::report_no_server(json, &err, &socket_path, "agent answer");
            }
        };
        // The liveness read and the write are consecutive frames on one
        // connection, so nothing this client sends interleaves between them.
        // Degradation is irrelevant: the pane is already known to be local.
        let snapshot = match phux_client::state::get_state_on(&mut conn).await {
            Ok(view) => view.into_snapshot_ignoring_degradation(),
            Err(err) => {
                return json_err::report_no_server(json, &err, &socket_path, "agent answer");
            }
        };
        if !snapshot.resources.iter().any(|info| info.id == pane) {
            return Refusal::new(
                json_err::codes::NO_SUCH_TARGET,
                format!("{label} is gone: it left between resolving the target and reading it"),
                "nothing was typed",
                crate::exit_codes::EXIT_FAILURE,
            )
            .emit(json);
        }
        // The sentinel lives in the live OSC title, which `GET_SCREEN`
        // carries; the snapshot's `title` is the user-set one.
        let title = match phux_client::snapshot::get_screen_on(&mut conn, 2, pane.clone()).await {
            Ok(screen) => screen.title,
            Err(err) => {
                return json_err::report_no_server(json, &err, &socket_path, "agent answer");
            }
        };
        let reported = match phux_client::ask::reported(&mut conn, &pane).await {
            Ok(reported) => reported,
            Err(err) => {
                return json_err::report_no_server(json, &err, &socket_path, "agent answer");
            }
        };

        let marker = match live_ask(title.as_deref(), reported, id) {
            Ok(marker) => marker,
            Err(refusal) => return refusal.emit(json),
        };
        let (answer, source) = match select_answer(&marker, choice, text, allow_unlisted) {
            Ok(pair) => pair,
            Err(refusal) => return refusal.emit(json),
        };

        match asker_gone(&mut conn, &pane).await {
            Ok(false) => {}
            Ok(true) => return closed(&mut conn, &pane, &marker, &label).await.emit(json),
            Err(err) => {
                return json_err::report_no_server(json, &err, &socket_path, "agent answer");
            }
        }
        let uuid = uuid::Uuid::new_v4();
        let Some(operation_id) = InputOperationId::new(uuid.into_bytes()) else {
            return Refusal::new(
                codes::ANSWER_REFUSED,
                "could not mint an operation id",
                "report this: a v4 UUID cannot be all-zero",
                crate::exit_codes::EXIT_FAILURE,
            )
            .emit(json);
        };
        // `Busy` is not retried (unlike `agent prompt`): the liveness check
        // would go stale while waiting, so the caller re-runs the command.
        let verdict = deliver_answer(&mut conn, &pane, operation_id, 1, &answer).await;
        if matches!(verdict, Ok(ApplyVerdict::Acked)) {
            // Best effort: the answer is delivered either way, and a server
            // that cannot withdraw keeps showing the question.
            let _ = withdraw(&mut conn, pane.clone(), marker.id.clone()).await;
        }
        drop(conn);
        match verdict {
            Ok(ApplyVerdict::Acked) => {
                report_answered(json, &label, &marker, &answer, source, &uuid)
            }
            Ok(verdict) => refusal_for_verdict(verdict, &label).emit(json),
            Err(err) => json_err::report_no_server(json, &err, &socket_path, "agent answer"),
        }
    })
}

/// The asker is gone (its shell has the foreground again, at its prompt):
/// withdraw the question so no client keeps offering it, and refuse.
async fn closed(
    conn: &mut Connection,
    pane: &phux_protocol::ResourceId,
    marker: &AskMarker,
    label: &str,
) -> Refusal {
    let _ = withdraw(conn, pane.clone(), marker.id.clone()).await;
    Refusal::new(
        codes::NO_ACTIVE_ASK,
        format!("{label}: {QUESTION_CLOSED} (its shell is back at the prompt)"),
        "nothing was typed: the answer would have run as a shell command",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// Report a delivered answer.
fn report_answered(
    json: bool,
    label: &str,
    marker: &AskMarker,
    answer: &str,
    source: AnswerSource,
    operation: &uuid::Uuid,
) -> ExitCode {
    if !json {
        outln!("answered {} on {label}: {answer}", marker.id);
        return ExitCode::SUCCESS;
    }
    crate::output::json(&answered_document(label, marker, answer, source, operation))
}

/// The `agent answer --json` success document. Its shape is documented in
/// docs/building.md and checked against it by a test.
fn answered_document(
    label: &str,
    marker: &AskMarker,
    answer: &str,
    source: AnswerSource,
    operation: &uuid::Uuid,
) -> AgentAnswerDocument {
    AgentAnswerDocument {
        schema_version: V1,
        terminal: label.to_owned(),
        ask: AnsweredAsk {
            id: marker.id.clone(),
            question: marker.question.clone(),
            suggestions: marker.suggestions.clone(),
        },
        answer: answer.to_owned(),
        source: source.as_str(),
        operation_id: operation.to_string(),
        delivered: true,
    }
}

#[cfg(test)]
mod tests;
