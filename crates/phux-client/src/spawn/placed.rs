mod refusal;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_spawn_carries_its_retention() {
        let frame = |secs: Option<Option<u32>>| FrameKind::SpawnResource {
            request_id: 1,
            group: phux_protocol::ids::GroupId::new(1),
            command: None,
            cwd: None,
            env: None,
            term: None,
            satellite: None,
            owner_terminal: None,
            agent_session: None,
            initial_size: None,
            resource: secs.map(|secs| {
                Box::new(
                    phux_protocol::wire::frame::SpawnResource::default().with_retain_secs(secs),
                )
            }),
        };
        let retain = |secs: Option<Option<u32>>| {
            SpawnIntent::from_frame(frame(secs), None).map(|i| i.retain_secs)
        };
        assert!(matches!(retain(None), Ok(None)));
        assert!(matches!(retain(Some(Some(0))), Ok(Some(0))));
        assert!(matches!(retain(Some(Some(30))), Ok(Some(30))));
    }

    #[test]
    fn a_pane_missing_from_the_layout_is_not_placed() {
        let doc = phux_protocol::wire::frame::ArrangementDoc { groups: Vec::new() };
        let Some(key) = ResourceKey::new([7; 16]) else {
            panic!("nonzero key");
        };
        assert!(matches!(
            anchor_entry(&doc, key),
            Err(PlacedSpawnError::NotPlaced)
        ));
    }

    #[test]
    fn agent_launch_keeps_real_provenance_and_native_provider_env() {
        let record = AgentSessionRecord::new("tools", "claude", "native-42").unwrap();
        let encoded = record.encode().unwrap();
        let launch = launch_spec(
            Some(vec!["agent".into(), "--resume".into(), "native-42".into()]),
            Some("/workspace".into()),
            Some(vec![
                ("PHUX_CLAUDE_SESSION_ID".into(), "native-42".into()),
                ("CARGO_TARGET_DIR".into(), "/build".into()),
            ]),
            Some(encoded.clone()),
            Some(&record),
        );
        assert_eq!(
            launch.command,
            [
                "/usr/bin/env",
                "PHUX_CLAUDE_SESSION_ID=native-42",
                "agent",
                "--resume",
                "native-42",
            ]
        );
        assert_eq!(
            launch.env,
            [("CARGO_TARGET_DIR".to_owned(), "/build".to_owned())]
        );
        assert_eq!(launch.cwd.as_deref(), Some("/workspace"));
        assert_eq!(launch.restore, Some(encoded));
    }
}
