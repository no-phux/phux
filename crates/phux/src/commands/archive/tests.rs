#[cfg(test)]
mod tests {
    
    
    
    

    use super::*;

    #[test]
    fn import_preserves_raw_recipe_and_resume_identity_without_resolving_templates() {
        let archive = model::parse_archive(r#"{"schema_version":2,"sessions":[{"name":"inert","windows":[{"name":"main","panes":[{"command":["old-disabled-provider","--dangerous"],"cwd":"/missing/archived/path","env":{"EXECUTABLE_INPUT":"exact"},"agent_session":{"plugin_id":"disabled-plugin","integration_id":"disabled-integration","native_id":"resume-123"}}]}]}]}"#).unwrap();
        let plan = model::restore_plan(&archive, &[]).unwrap();
        let create = &plan.creates[0];
        let launch = pane_launch(&PaneSource::seed(create), &create.name, &mut Vec::new()).unwrap();
        assert_eq!(launch.command, ["old-disabled-provider", "--dangerous"]);
        assert!(
            launch
                .env
                .iter()
                .any(|(key, value)| key == "EXECUTABLE_INPUT" && value == "exact")
        );
        let provenance: serde_json::Value =
            serde_json::from_slice(launch.restore.as_ref().unwrap()).unwrap();
        assert_eq!(provenance["integration_id"], "disabled-integration");
        assert_eq!(provenance["native_id"], "resume-123");
    }

    #[test]
    fn a_restored_session_carries_its_project_link_beside_its_label() {
        let archive = model::parse_archive(
            r#"{"schema_version": 2, "sessions": [
                {"name": "api", "project": "api", "project_link": "phux", "windows": []}
            ]}"#,
        )
        .expect("archive parses");
        let plan = model::restore_plan(&archive, &[]).expect("restore plan");
        let attrs = session_attrs(&plan.creates[0], Path::new("/srv"));
        assert!(attrs.contains(&("project".to_owned(), "api".to_owned())));
        assert!(attrs.contains(&(
            phux_core::project_identity::attr::LINK.to_owned(),
            "phux".to_owned()
        )));
    }

    /// Against an `ORGANIZATION` server the archive reads and writes the
    /// typed arrangement, never the `phux.tui.layout/v1` key.
    mod organization {
        
        
        
        

        

    }
}
