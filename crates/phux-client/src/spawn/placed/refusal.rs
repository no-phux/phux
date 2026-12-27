//! How placement failures read on the CLI and MCP surfaces.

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
