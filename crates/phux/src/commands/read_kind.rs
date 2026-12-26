//! The CLI side of kind dispatch ([`phux_client::read`]): the refusals, as
//! usage errors, and the document branches of `phux snapshot` and
//! `phux wait`. A tree prints what `phux agent tree snapshot` prints, and a
//! surface or a document written to `--out` what `phux agent surface|doc
//! snapshot --out` prints.

use std::path::Path;
use std::process::ExitCode;

use crate::commands::attach::far::{address, asked};
use phux_client::attach::AttachError;
use phux_client::deadline::Deadline;
use phux_client::read::{
    self, DocumentWait, Resolved, TerminalOnly, TextMatch, WaitError, WrongKind,
};
use phux_client::tree::{Document, Kind, TreeError};
use phux_client::wait::Condition;
use phux_protocol::ids::ResourceId;

use crate::commands::agent::tree::{print_document, report};
use crate::commands::json_err::{self, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE, EXIT_WAIT_TIMEOUT};

/// A verb refused for the resource's kind: `wrong_resource_kind`, exit 2.
pub(crate) fn wrong_kind(json: bool, err: &WrongKind) -> ExitCode {
    wrong_kind_refusal(err).emit(json)
}

/// The refusal behind [`wrong_kind`].
pub(crate) fn wrong_kind_refusal(err: &WrongKind) -> json_err::Refusal {
    let err = &WrongKind {
        resource: there(&err.resource),
        parent: err.parent.as_ref().map(there),
        ..*err
    };
    json_err::Refusal::new(
        codes::WRONG_RESOURCE_KIND,
        err.to_string(),
        err.remedy(),
        EXIT_USAGE,
    )
}

/// `id` as this computer names it, when it is on one that was asked.
fn there(id: &ResourceId) -> ResourceId {
    match (id, asked()) {
        (ResourceId::Local { id }, Some(computer)) => ResourceId::satellite(computer, *id),
        _ => id.clone(),
    }
}

/// A Terminal option given for another kind: a usage error, exit 2.
pub(crate) fn terminal_only(json: bool, err: &TerminalOnly) -> ExitCode {
    usage(
        json,
        err.to_string(),
        format!("drop `{}`, or name a terminal", err.option),
    )
}

/// `--out` given for a Terminal, whose screen prints on stdout.
pub(crate) fn out_on_terminal(json: bool, resolved: &Resolved) -> ExitCode {
    usage(
        json,
        format!(
            "`--out` writes a document's content to a file, and {} is a terminal",
            address(&resolved.id)
        ),
        "drop `--out`; a terminal's screen prints on stdout",
    )
}

/// A document wait with no text to match: `--idle` reads a screen.
fn needs_text(json: bool, resolved: &Resolved) -> ExitCode {
    usage(
        json,
        format!(
            "{} is {}, which has no idle: a wait on it matches text",
            address(&resolved.id),
            read::kind_label(resolved.kind)
        ),
        "pass `--until TEXT` or `--regex PATTERN`",
    )
}

fn usage(json: bool, message: String, remedy: impl Into<String>) -> ExitCode {
    json_err::Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE).emit(json)
}

fn report_read(json: bool, socket: &Path, verb: &str, err: &TreeError) -> ExitCode {
    match err {
        TreeError::Protocol(err @ AttachError::Io(_)) => {
            json_err::report_no_server(json, err, socket, verb)
        }
        other => report(json, other),
    }
}

/// `phux snapshot` of a document resource. A surface needs `--out`; a
/// binary document without one prints its size and type.
pub(crate) async fn snapshot_document(
    socket: &Path,
    resolved: &Resolved,
    kind: Kind,
    out: Option<&Path>,
    json: bool,
) -> ExitCode {
    if kind == Kind::Surface && out.is_none() {
        return usage(
            json,
            format!(
                "{} is a pixel surface: its image goes to a file, not the terminal",
                address(&resolved.id)
            ),
            "pass `--out FILE`",
        );
    }
    let document = match read::document(socket, &resolved.id).await {
        Ok(document) => document,
        Err(err) => return report_read(json, socket, "snapshot", &err),
    };
    match kind {
        Kind::Document => print_snapshot(json, out, &document),
        _ => print_document(kind, json, out, &document),
    }
}

/// A typed document: to the file, else its text, or its size and type.
pub(crate) fn print_snapshot(json: bool, out: Option<&Path>, document: &Document) -> ExitCode {
    match out {
        None => print_unfiled(json, document),
        Some(_) => print_document(Kind::Document, json, out, document),
    }
}

/// A typed document with no `--out`: its text, or its size and type.
fn print_unfiled(json: bool, document: &Document) -> ExitCode {
    if json {
        outln!("{}", read::document_json(document));
        return ExitCode::SUCCESS;
    }
    if read::text_of(Kind::Document, document).is_some() {
        return print_document(Kind::Document, false, None, document);
    }
    outln!(
        "{} bytes of {} (seq {}); pass `--out FILE` to write it",
        document.bytes.len(),
        document.content_type.as_deref().unwrap_or("unknown type"),
        document.seq
    );
    ExitCode::SUCCESS
}

/// `phux wait` on a tree or a text document: exit 0 once a document's text
/// meets `condition`, 124 when `deadline` passes, 1 when it closes first,
/// and 2 for an idle wait, which reads a screen.
pub(crate) async fn wait_document(
    socket: &Path,
    resolved: &Resolved,
    kind: Kind,
    condition: &Condition,
    deadline: Deadline,
    json: bool,
) -> ExitCode {
    let Some(matcher) = TextMatch::of(condition) else {
        return needs_text(json, resolved);
    };
    let waited = read::wait_document(socket, &resolved.id, kind, matcher, deadline).await;
    let id = address(&resolved.id);
    match waited {
        Ok(DocumentWait::Matched { document, .. }) => {
            if !json {
                return ExitCode::SUCCESS;
            }
            if kind == Kind::Tree {
                return print_document(Kind::Tree, true, None, &document);
            }
            outln!("{}", read::document_json(&document));
            ExitCode::SUCCESS
        }
        Ok(DocumentWait::TimedOut { .. }) => json_err::Refusal::new(
            codes::TIMED_OUT,
            format!("wait timed out: {}", super::wait::missed(&id, condition)),
            "raise `--timeout`, or read it with `phux snapshot` to see why the condition \
                 never held",
            EXIT_WAIT_TIMEOUT,
        )
        .emit(json),
        Ok(DocumentWait::Closed { .. }) => json_err::Refusal::new(
            codes::WORKLOAD,
            format!("{id} closed before a document matched"),
            "its producer closed it",
            EXIT_FAILURE,
        )
        .emit(json),
        Err(err @ WaitError::NotText { .. }) => {
            usage(json, err.to_string(), "wait on a text document or a tree")
        }
        Err(WaitError::Tree(err)) => report_read(json, socket, "wait", &err),
    }
}
