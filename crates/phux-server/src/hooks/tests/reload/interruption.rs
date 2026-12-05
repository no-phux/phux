use super::*;

#[test]
fn replacement_preserves_captured_streams_in_the_actual_interruption_record() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("plugin-runs.jsonl");
        let owner = spawn_hook_dispatcher(
            catalog(
                tmp.path(),
                "diagnostic",
                "printf 'stdout-before-retirement\\n'; printf 'stderr-before-retirement\\n' >&2; echo $$ > ready; exec /bin/sleep 30",
            ),
            None,
            Some(log.clone()),
        );
        owner.fire(HookEvent::new(PANE_EXIT, []));
        wait_for(&tmp.path().join("ready")).await;
        let started = Instant::now();
        owner.replace(HookCatalog::default(), tmp.path()).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        let text = std::fs::read_to_string(log).unwrap();
        let records: Vec<phux_plugin::run_log::RunRecord> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert!(
            record
                .error
                .as_deref()
                .unwrap()
                .contains("retired by activation replacement")
        );
        assert_eq!(
            record.outcome, None,
            "interruption is not a timeout or completion"
        );
        assert_eq!(record.exit_code, None);
        assert!(!record.succeeded());
        assert!(record.stdout.contains("stdout-before-retirement"));
        assert!(record.stderr.contains("stderr-before-retirement"));
        assert!(record.stdout.len() <= phux_plugin::run_log::OUTPUT_LIMIT_BYTES);
        assert!(record.stderr.len() <= phux_plugin::run_log::OUTPUT_LIMIT_BYTES);
    });
}
