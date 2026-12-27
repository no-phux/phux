//! Resolve organization targets and project their typed refusals.
use super::{
    CliError, Connection, KeyMatch, KeyNames, OrgError, OrgFilter, OrgInventory, Refusal, Selector,
    Target, codes, org,
};

impl Refusal {
    /// An organization request that failed: refusals exit 2, everything
    /// else 1.
    pub(super) fn org(verb: &str, err: &OrgError) -> Self {
        let exit = match err {
            OrgError::Refused(_) | OrgError::Server { .. } | OrgError::Ambiguous { .. } => 2,
            _ => 1,
        };
        let remedy = match err {
            OrgError::Unsupported => "upgrade the server (`phux upgrade`)",
            OrgError::OutcomeUnknown { .. } => {
                "inspect authoritative state with phux ls; keep the original operation id and do not blindly replay"
            }
            OrgError::NotFound(_) => "run `phux ls` to see sessions and panes",
            _ => "run `phux ls` to see the current state, then retry",
        };
        Self::new(err.code(), format!("{verb}: {err}"), remedy, exit).with_recovery(err.recovery())
    }
}

/// Read every record.
pub(super) async fn records(conn: &mut Connection, verb: &str) -> Result<OrgInventory, Refusal> {
    org::fetch(conn, OrgFilter::All, 1)
        .await
        .map_err(|err| Refusal::org(verb, &err))
}
