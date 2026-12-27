//! Fleet level reads and inventory-only filtering.

#[cfg(test)]
mod tests {
    

    use phux_client::agent::detect::{PaneEvidence, infer_agent_state};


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
