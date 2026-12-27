//! Fleet level reads and inventory-only filtering.

#[cfg(test)]
mod tests {
    use phux_client::agent_meta::{AgentMetaState, AgentRecord};

    use phux_client::agent::detect::{PaneEvidence, infer_agent_state};

    use super::ListFlags;

    #[test]
    fn list_filters_combine_states_with_cross_field_query_words() {
        let mut evidence = PaneEvidence::for_test("mini/@7", Some("Fix flaky tests"), &[]);
        evidence.cwd = Some("/src/backend".to_owned());
        evidence.record = Some(AgentRecord {
            name: "reviewer".to_owned(),
            kind: Some("claude".to_owned()),
            state: AgentMetaState::Blocked,
            ..AgentRecord::default()
        });
        let report = infer_agent_state(&evidence, &[]);
        let flags = ListFlags {
            state: vec!["blocked".to_owned(), "done".to_owned()],
            query: Some("  BACKEND\tClaude mini ".to_owned()),
            ..ListFlags::default()
        };
        assert!(flags.filter().matches(&report));
        assert!(ListFlags::default().filter().matches(&report));
        assert!(
            !ListFlags {
                state: vec!["working".to_owned()],
                ..flags
            }
            .filter()
            .matches(&report)
        );
        assert!(!report.matches_query("backend missing"));
        assert!(report.matches_query("tests reviewer"));
        assert!(report.matches_query(" \n\t "));
    }

    #[test]
    fn list_queries_do_not_search_screen_contents_or_provenance() {
        let evidence = PaneEvidence::for_test("@7", None, &["private transcript needle"]);
        let mut report = infer_agent_state(&evidence, &[]);
        assert!(!report.matches_query("private"));
        report.explanation = "private explanation".to_owned();
        assert!(!report.matches_query("private"));
        report.address = Some("%builder".to_owned());
        assert!(report.matches_query("%builder"));
        report.title = Some("Réparer".to_owned());
        assert!(report.matches_query("RÉPARER"));
    }
}
