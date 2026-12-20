//! The document `phux organize --json` prints and `phux_organize` returns.
//! Its JSON Schema is that tool's published output schema, so the two
//! cannot drift.

use phux_client_core::organize::{Journal, Plan};
use phux_client_runtime::organize::{Report, Step};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;

use crate::agent::document::{V1, object, object_or_null};

/// `phux organize --json` and `phux_organize`: the plan, and what applying
/// it did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OrganizeDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The judge that made the plan.
    #[schemars(schema_with = "judge")]
    pub judge: &'static str,
    /// Why Jev was not used when it was asked for.
    pub judge_error: Option<&'a str>,
    /// Whether the plan was only returned.
    pub dry_run: bool,
    /// Every pane the plan judged.
    pub panes_considered: usize,
    /// The moves, creates, and renames planned, and the panes kept.
    #[schemars(schema_with = "object")]
    pub plan: &'a Plan,
    /// The undo journal of what took effect; null for a dry run.
    #[schemars(schema_with = "object_or_null")]
    pub applied: Option<&'a Journal>,
    /// Steps the server refused or that could not be sent.
    pub failures: Vec<StepEntry<'a>>,
    /// Steps left alone because the records changed.
    pub skipped: Vec<StepEntry<'a>>,
}

/// One step that did not take effect.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StepEntry<'a> {
    /// What the step was.
    pub step: &'a str,
    /// A stable lowercase code.
    pub code: &'static str,
    /// Why it did not take effect.
    pub message: &'a str,
}

fn judge(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["jev", "heuristic"] })
}

/// The result document `phux organize --json` prints and `phux_organize`
/// returns.
#[must_use]
pub fn document<'a>(
    plan: &'a Plan,
    applied: Option<&'a Report>,
    judge_error: Option<&'a str>,
    dry_run: bool,
) -> OrganizeDocument<'a> {
    OrganizeDocument {
        schema_version: V1,
        judge: plan.judge.as_str(),
        judge_error,
        dry_run,
        panes_considered: plan.moves.len() + plan.kept.len(),
        plan,
        applied: applied.map(|applied| &applied.journal),
        failures: steps(applied.map_or(&[][..], |applied| applied.failures.as_slice())),
        skipped: steps(applied.map_or(&[][..], |applied| applied.skipped.as_slice())),
    }
}

/// Steps as the documents carry them: `{ step, code, message }`.
pub(super) fn steps(steps: &[Step]) -> Vec<StepEntry<'_>> {
    steps
        .iter()
        .map(|step| StepEntry {
            step: &step.step,
            code: step.code,
            message: &step.message,
        })
        .collect()
}
