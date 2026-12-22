//! `phux notify` — post a note for a pane: the `phux.note/v1` record, which
//! clients show as a toast, and as a system notification when the pane is
//! out of sight (`docs/scripting.md#notes`). `phux notify-mode` sets a pane's
//! `phux.notify/v1` mode (`docs/status-bar.md#muting-a-pane`).

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client_core::note::{MAX_NOTE_BYTES, Note, NoteLevel, parse_note};

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{PaneNotify, RESOURCE_NOTE_KEY, Scope};

use super::record::{with_target_pane, with_targets};
use crate::commands::json_err::{self, codes};
use crate::commands::{NoteLevelArg, NotifyModeArg, warn_interleaved_degradation};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// Write the note to TARGET (default: the pane this runs in, else the
/// focused pane) and confirm it with a read-back.
pub(crate) fn run_notify(
    title: &str,
    body: Option<&str>,
    level: NoteLevelArg,
    pane: Option<&str>,
    id: Option<&str>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let note = Note {
        level: match level {
            NoteLevelArg::Info => NoteLevel::Info,
            NoteLevelArg::Warn => NoteLevel::Warn,
            NoteLevelArg::Error => NoteLevel::Error,
        },
        title: title.to_owned(),
        body: body.map(str::to_owned),
        at: phux_resource::now_unix_ms(),
        notify: false,
        id: id.map(str::to_owned),
    };
    let value = serde_json::to_vec(&note).unwrap_or_default();
    if value.len() > MAX_NOTE_BYTES {
        return usage_error(json, &format!("the note is over {MAX_NOTE_BYTES} bytes"));
    }
    if parse_note(&value).is_none() {
        return usage_error(json, "the note needs a title");
    }
    // Inside a pane the note is about that pane.
    let at = socket
        .clone()
        .unwrap_or_else(phux_config::socket::default_socket_path);
    let target = match crate::commands::resource::target_or_own(pane.map(str::to_owned), &at) {
        Ok(target) => target,
        Err(refusal) => return refusal.emit(json),
    };
    with_target_pane(
        target.as_deref(),
        socket,
        "notify",
        None,
        json,
        move |conn, pane| {
            Box::pin(async move {
                let (held, degradation) = phux_client::note::post(conn, 100, &pane, value).await?;
                warn_interleaved_degradation(&degradation);
                let selector = phux_client::selector::format_terminal_id(&pane);
                if !held && !holds_a_note(conn, &pane).await? {
                    return Ok(json_err::Refusal::new(
                        codes::AGENT_RECORD_UNCONFIRMED,
                        format!("the note for {selector} could not be confirmed"),
                        "retry; run `phux doctor` if notes keep failing",
                        EXIT_FAILURE,
                    )
                    .emit(json));
                }
                if json {
                    return Ok(crate::output::json(&serde_json::json!({
                        "schema_version": 1,
                        "terminal": selector,
                        "note": note,
                    })));
                }
                Ok(ExitCode::SUCCESS)
            })
        },
    )
}

/// Whether `pane` holds some note. The server drops a note past its
/// per-pane rate limit, and a newer note can replace ours before the read;
/// neither is the caller's error.
async fn holds_a_note(
    conn: &mut phux_client::attach::connection::Connection,
    pane: &ResourceId,
) -> Result<bool, phux_client::attach::AttachError> {
    let (answer, _) = conn
        .request_metadata(
            102,
            Scope::Resource(pane.clone()),
            RESOURCE_NOTE_KEY.to_owned(),
        )
        .await?
        .into_parts();
    Ok(answer
        .ok()
        .flatten()
        .as_deref()
        .and_then(parse_note)
        .is_some())
}

/// Set the notify mode of every pane TARGET names (one pane, or each pane
/// of a session, group or tag), each confirmed with a read-back.
pub(crate) fn run_notify_mode(
    target: &str,
    mode: NotifyModeArg,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let mode = match mode {
        NotifyModeArg::On => PaneNotify::On,
        NotifyModeArg::UnreadOnly => PaneNotify::UnreadOnly,
        NotifyModeArg::Off => PaneNotify::Off,
    };
    with_targets(
        Some(target),
        socket,
        "notify-mode",
        None,
        json,
        true,
        move |conn, panes| {
            Box::pin(async move {
                let mut set = Vec::with_capacity(panes.len());
                let mut request_id = 100_u32;
                for pane in panes {
                    let (held, degradation) =
                        phux_client::note::set_mode(conn, request_id, &pane, mode).await?;
                    request_id = request_id.wrapping_add(2);
                    warn_interleaved_degradation(&degradation);
                    let selector = phux_client::selector::format_terminal_id(&pane);
                    if !held {
                        return Ok(json_err::Refusal::new(
                            codes::AGENT_RECORD_UNCONFIRMED,
                            format!("the notify mode of {selector} could not be confirmed"),
                            "retry; run `phux doctor` if it keeps failing",
                            EXIT_FAILURE,
                        )
                        .emit(json));
                    }
                    set.push(selector);
                }
                if json {
                    return Ok(crate::output::json(&serde_json::json!({
                        "schema_version": 1,
                        "terminals": set,
                        "mode": mode.as_str(),
                    })));
                }
                Ok(ExitCode::SUCCESS)
            })
        },
    )
}

fn usage_error(json: bool, message: &str) -> ExitCode {
    json_err::Refusal::new(
        codes::USAGE_ERROR,
        message,
        "see `phux notify --help`",
        EXIT_USAGE,
    )
    .emit(json)
}
