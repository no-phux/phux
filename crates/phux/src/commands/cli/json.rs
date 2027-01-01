//! `--json`, as most verbs take it.

use usage::Args;

/// The shared `--json` declaration for the core server-talking verbs.
/// Verb-scoped rather than global so help stays honest, and with no `-j`
/// short flag (`docs/scripting.md#json-output-and-errors`).
#[derive(Debug, Args)]
pub(crate) struct JsonOpt {
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}
