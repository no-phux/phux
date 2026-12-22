//! `phux tag` — read and write a Terminal's L3 tags (`phux.tags/v1`,
//! ADR-0027), which the `#tag` selector addresses. The round trips live in
//! [`phux_client::tags`].

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::pane_requests::TagAction as Performed;
use phux_client::selector;
use phux_client::tags::TagError;
use phux_protocol::ids::ResourceId;

use crate::commands::ctx::{self, Ctx};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::{TagAction, partial};
use crate::exit_codes::{EXIT_FAILURE, EXIT_PARTIAL_VIEW};

/// Dispatch `phux tag <action>`.
pub(crate) fn run(args: crate::commands::TagArgs, socket: Option<PathBuf>) -> ExitCode {
    let action = args.action;
    let (target, json) = match &action {
        TagAction::Ls { target, json }
        | TagAction::Add { target, json, .. }
        | TagAction::Rm { target, json, .. } => (target, json.json),
    };
    ctx::run_local(socket, json, |ctx| {
        let selector = crate::commands::targets::parse_target(Some(target))?;
        let (op, performed) = match &action {
            TagAction::Ls { .. } => (phux_client::tags::TagOp::List, Performed::Ls),
            TagAction::Add { tags, .. } => (phux_client::tags::TagOp::Add(tags), Performed::Add),
            TagAction::Rm { tags, .. } => (phux_client::tags::TagOp::Remove(tags), Performed::Rm),
        };
        let outcome = ctx
            .rt
            .block_on(phux_client::tags::apply(ctx.socket(), &selector, op))
            .map_err(|err| tag_refusal(ctx, target, err))?;
        // A `#tag` set resolved against a partial fleet is a subset of the
        // real one; the writes land on that subset only. Under `--json` this
        // stays a prose stderr warning ahead of the document, per the
        // contract's warnings rule.
        partial::warn_partial_view("tag", &outcome.view);
        for message in outcome.interleaved {
            warn!("partial results — {message}");
        }
        Ok(print_rows(json, performed, &outcome.rows))
    })
}

/// Why a tag read or write did not happen. A miss gets the distinct
/// partial-view status, unlike the shared single-pane resolver.
fn tag_refusal(ctx: &Ctx<PathBuf>, target: &str, err: TagError) -> Refusal {
    match err {
        TagError::Attach(err) => ctx.unreachable(&err, "tag"),
        TagError::Agent(err) => crate::commands::agent_refusal(&err, false),
        // Every `phux tag` target is Terminal-scoped, and `panes` is the list
        // a hub aggregates. An empty match against a degraded snapshot is
        // unresolved, not absent.
        TagError::Miss { degradation } => {
            partial::target_miss(Some(target), &degradation, EXIT_PARTIAL_VIEW)
        }
        TagError::WriteRefused { message } => Refusal::new(
            codes::TRANSPORT,
            message,
            "run `phux doctor` for a health check",
            EXIT_FAILURE,
        ),
    }
}

/// Print the per-pane tag rows: the human table (a pane's selector and its
/// tags per row) or, under `--json`, [`phux_client::tags::tag_document`].
fn print_rows(json: bool, action: Performed, rows: &[(ResourceId, Vec<String>)]) -> ExitCode {
    if json {
        return crate::output::json(&phux_client::tags::tag_document(action, rows));
    }
    tags_table(rows).print();
    ExitCode::SUCCESS
}

/// The tag table: each pane's canonical, reusable selector and its tags.
fn tags_table(rows: &[(ResourceId, Vec<String>)]) -> crate::human::Table {
    let mut table = crate::human::Table::new(&["PANE", "TAGS"]);
    for (id, tags) in rows {
        table.row([selector::format_terminal_id(id), tags.join(" ")]);
    }
    table
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn satellite_tag_output_uses_canonical_selector() {
        let rows = [
            (
                ResourceId::satellite("region/@build", 7),
                vec!["ci".to_owned(), "urgent".to_owned()],
            ),
            (ResourceId::local(3), Vec::new()),
        ];
        assert_eq!(
            tags_table(&rows).lines(),
            [
                "PANE              TAGS",
                "region/@build/@7  ci urgent",
                "@3",
            ]
        );
    }

    #[test]
    fn tags_document_pins_the_shape() {
        let rows = vec![
            (
                ResourceId::local(7),
                vec!["build".to_owned(), "ci".to_owned()],
            ),
            (ResourceId::satellite("edge", 3), Vec::new()),
        ];
        let doc = phux_client::tags::tag_document(Performed::Add, &rows);
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["action"], "add");
        assert_eq!(doc["terminals"].as_array().map(Vec::len), Some(2));
        let (first, second) = (&doc["terminals"][0], &doc["terminals"][1]);
        assert_eq!(first["terminal"], "@7");
        assert_eq!(first["tags"][0], "build");
        assert_eq!(first["tags"][1], "ci");
        assert_eq!(second["terminal"], "edge/@3");
        assert_eq!(
            second["tags"].as_array().map(Vec::len),
            Some(0),
            "an untagged Terminal is an empty list, never an absent key"
        );
        // Exactly these top-level keys, so additive growth is deliberate.
        assert_eq!(doc.as_object().map(serde_json::Map::len), Some(3));
    }
}
