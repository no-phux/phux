//! How placement failures read on the CLI and MCP surfaces.

use phux_protocol::wire::frame::Refusal;

use crate::contract::{self, codes};
use crate::org::OrgError;
use crate::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};

use super::PlacedSpawnError;

impl PlacedSpawnError {
    /// Project placement failures consistently on the CLI and MCP surfaces.
    #[must_use]
    pub fn refusal(&self, target: &str) -> (contract::Refusal, u8) {
        if let Self::AwaitingRestore(session) = self {
            return (contract::awaiting_restore(target, session), 1);
        }
        if let Some(missing) = self.missing_session_refusal() {
            return missing;
        }
        if let Some(failed) = self.launch_failed_refusal(target) {
            return failed;
        }
        let (code, remedy, exit) = match self {
            Self::Invalid(_) => (
                codes::USAGE_ERROR,
                "omit that option or spawn without a target",
                2,
            ),
            Self::Attach(_) => (codes::TRANSPORT, "check the selected server", 1),
            Self::Ambiguous(_) => (
                codes::AMBIGUOUS_TARGET,
                "name one pane by its @id to place the new pane beside it",
                2,
            ),
            Self::Agent(err) => (err.code(), err.remedy(), err.exit_code()),
            Self::Miss(miss) if !miss.degradation.is_complete() => (
                codes::PARTIAL_VIEW,
                "check the server and its satellite connections",
                3,
            ),
            Self::NotPlaced => (
                codes::NO_SUCH_TARGET,
                "inspect the current arrangement with `phux ls` before retrying",
                1,
            ),
            // `AwaitingRestore` returned above with its own refusal.
            Self::Miss(_) | Self::AwaitingRestore(_) => (
                codes::NO_SUCH_TARGET,
                "run `phux ls` to see live sessions and panes",
                1,
            ),
            Self::Satellite => (
                codes::SATELLITE_TARGET,
                "run the verb against the authority that owns the target",
                1,
            ),
            Self::Organization(OrgError::Unsupported) => (
                codes::UNSUPPORTED_SERVER,
                "upgrade the server: placement needs CREATE_PLACEMENT, retention CREATE_RETAIN",
                1,
            ),
            Self::Organization(OrgError::Refused(Refusal::DuplicateOperation)) => (
                codes::IDEMPOTENCY_CONFLICT,
                "use a fresh key only for a new intention",
                2,
            ),
            Self::Organization(err) => (
                err.code(),
                "inspect the current arrangement with `phux ls` before retrying",
                1,
            ),
            Self::Unknown { .. } => (
                codes::SPAWN_OUTCOME_UNKNOWN,
                "look up the original receipt with `phux terminal operation` or inspect the current arrangement; do not blindly retry",
                1,
            ),
            Self::NoHandle { .. } | Self::LaunchFailed { .. } => (
                codes::SPAWN_FAILED,
                "inspect the original receipt with `phux terminal operation`; do not blindly retry",
                1,
            ),
        };
        let message = match self {
            Self::Miss(miss) if !miss.degradation.is_complete() => format!(
                "could not resolve {target}: this server's view of the fleet is incomplete ({})",
                miss.degradation.notices().join("; ")
            ),
            Self::Miss(_) => format!("no such target: {target}"),
            Self::Organization(OrgError::Unsupported) => {
                "this server does not support atomic placement".to_owned()
            }
            _ => self.to_string(),
        };
        let mut error = contract::Refusal::new(code, message, remedy);
        if let Some(recovery) = self.recovery() {
            error = error.with_recovery(recovery);
        }
        (error, exit)
    }

    fn recovery(&self) -> Option<Recovery> {
        let (authority, operation, certainty) = match self {
            Self::Unknown {
                authority,
                operation,
                ..
            } => (authority, operation, EffectCertainty::Unknown),
            Self::NoHandle {
                authority,
                operation,
                ..
            }
            | Self::LaunchFailed {
                authority,
                operation,
                ..
            } => (authority, operation, EffectCertainty::Applied),
            _ => return None,
        };
        Some(
            Recovery::new(
                ScopeKind::OrganizationAuthority,
                Some(operation.to_hex()),
                certainty,
                NextAction::Reconcile,
            )
            .with_scope_id(Some(&authority.to_string())),
        )
    }

    /// One line naming the command and why it did not start, one naming the
    /// next command; the operation identity stays in `error.recovery`.
    fn launch_failed_refusal(&self, target: &str) -> Option<(contract::Refusal, u8)> {
        let Self::LaunchFailed {
            program,
            diagnostic,
            pane,
            raw,
            ..
        } = self
        else {
            return None;
        };
        let reason = crate::session::launch_failure_reason(diagnostic.as_ref());
        let remedy = pane.map_or_else(
            || "fix that and run it again; `phux ls` shows the pane that failed".to_owned(),
            |key| {
                let pane = crate::org::KeyNames::new([*key.as_bytes()]).display(*key.as_bytes());
                let approve = if *raw { " --approve-raw" } else { "" };
                format!(
                    "the pane is kept; fix that, then `phux relaunch {pane}{approve}`, or \
                     remove it with `phux rm {pane} --yes`"
                )
            },
        );
        let mut error = contract::Refusal::new(
            codes::SPAWN_FAILED,
            format!("couldn't start {program} beside {target}: {reason}"),
            remedy,
        );
        if let Some(recovery) = self.recovery() {
            error = error.with_recovery(recovery);
        }
        Some((error, 1))
    }

    fn missing_session_refusal(&self) -> Option<(contract::Refusal, u8)> {
        let Self::Organization(OrgError::NotFound(what)) = self else {
            return None;
        };
        let session = what.strip_prefix("session ")?;
        Some((
            contract::Refusal::new(
                codes::NO_SUCH_TARGET,
                format!("no such session: {session}"),
                "run `phux ls` to see sessions, or create one with `phux new -s NAME`",
            ),
            1,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_did_not_start_reads_as_one_line_and_the_next_command() -> Result<(), String> {
        use phux_protocol::api::{LaunchDiagnostic, LaunchStage};
        use phux_protocol::ids::{AuthorityId, ResourceKey};
        let pane = ResourceKey::new([0xab; 16]).ok_or("nonzero key")?;
        let err = PlacedSpawnError::LaunchFailed {
            authority: AuthorityId::new([1; 16]).ok_or("nonzero authority")?,
            operation: crate::org::mint_operation(),
            program: "`nosuchcmd`".to_owned(),
            diagnostic: Some(LaunchDiagnostic {
                stage: LaunchStage::Exec,
                errno: Some(2),
            }),
            pane: Some(pane),
            raw: true,
        };
        let (refusal, exit) = err.refusal("build");
        assert_eq!(exit, 1);
        assert_eq!(refusal.code, codes::SPAWN_FAILED);
        assert_eq!(
            refusal.message,
            "couldn't start `nosuchcmd` beside build: command not found"
        );
        assert!(
            refusal
                .remedy
                .starts_with("the pane is kept; fix that, then `phux relaunch ^")
                && refusal
                    .remedy
                    .contains(" --approve-raw`, or remove it with `phux rm ^"),
            "{}",
            refusal.remedy
        );
        assert!(!refusal.remedy.contains("blindly"), "{}", refusal.remedy);
        let doc = contract::error_document(&refusal, exit);
        assert!(
            doc["error"]["recovery"]["operation_id"].is_string(),
            "JSON keeps the operation: {doc}"
        );
        Ok(())
    }

    #[test]
    fn missing_session_reads_as_no_such_session_with_create_hint() {
        let err = PlacedSpawnError::Organization(OrgError::NotFound("session ghost".to_owned()));
        let (refusal, exit) = err.refusal("ghost");
        assert_eq!(exit, 1);
        assert_eq!(refusal.code, codes::NO_SUCH_TARGET);
        assert_eq!(refusal.message, "no such session: ghost");
        assert!(
            refusal.remedy.contains("phux new -s NAME"),
            "{}",
            refusal.remedy
        );
    }
}
