use super::*;

mod completion;
mod interruption;

fn catalog(root: &Path, id: &str, script: &str) -> HookCatalog {
    HookCatalog {
        config_hooks: BTreeMap::new(),
        plugin_events: vec![PluginEventHook {
            plugin_id: "reload.plugin".into(),
            event_id: id.into(),
            on: PANE_EXIT.into(),
            command: vec!["/bin/sh".into(), "-c".into(), script.into()],
            plugin_root: root.to_path_buf(),
        }],
    }
}

async fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn replacement_cancels_owned_process_and_future_events_use_only_new_hook() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let old = catalog(
            tmp.path(),
            "old",
            // Record the call before publishing the pid, and publish it whole:
            // the test reads both as soon as `old.pid` exists.
            "echo old >> calls; echo $$ > old.pid.tmp; mv old.pid.tmp old.pid; exec /bin/sleep 30",
        );
        let owner = spawn_hook_dispatcher(old, None, Some(tmp.path().join("plugin-runs.jsonl")));
        owner.fire(HookEvent::new(PANE_EXIT, []));
        wait_for(&tmp.path().join("old.pid")).await;
        let pid: i32 = std::fs::read_to_string(tmp.path().join("old.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let new = catalog(
            tmp.path(),
            "new",
            "test -d \"$PHUX_PLUGIN_STATE\" && echo new >> calls; touch new.done",
        );
        owner.replace(new, tmp.path()).await;
        // The direct hook child was reaped before the new catalog was installed.
        assert!(matches!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
            Err(nix::errno::Errno::ESRCH)
        ));
        owner.fire(HookEvent::new(PANE_EXIT, []));
        wait_for(&tmp.path().join("new.done")).await;
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("calls")).unwrap(),
            "old\nnew\n"
        );
        owner.replace(HookCatalog::default(), tmp.path()).await;
        owner.fire(HookEvent::new(PANE_EXIT, []));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("calls")).unwrap(),
            "old\nnew\n"
        );
        let log = std::fs::read_to_string(tmp.path().join("plugin-runs.jsonl")).unwrap();
        assert!(log.contains("retired by activation replacement"), "{log}");
    });
}

#[test]
fn unchanged_hook_declarations_do_not_revive_previous_generation_events() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let source = catalog(tmp.path(), "same", "touch called");
        let owner = spawn_hook_dispatcher(
            source.clone(),
            None,
            Some(tmp.path().join("plugin-runs.jsonl")),
        );
        owner.fire(HookEvent::new(PANE_EXIT, []));
        owner.replace(source, tmp.path()).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!tmp.path().join("called").exists());
        owner.fire(HookEvent::new(PANE_EXIT, []));
        wait_for(&tmp.path().join("called")).await;
        owner.replace(HookCatalog::default(), tmp.path()).await;
    });
}

#[test]
fn event_queued_before_replacement_cannot_launch_through_new_catalog() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let owner = spawn_hook_dispatcher(
            catalog(tmp.path(), "old", "touch old"),
            None,
            Some(tmp.path().join("plugin-runs.jsonl")),
        );
        // No yield: the old event is queued but has not been dispatched.
        owner.fire(HookEvent::new(PANE_EXIT, []));
        owner
            .replace(catalog(tmp.path(), "new", "touch new"), tmp.path())
            .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!tmp.path().join("old").exists());
        assert!(
            !tmp.path().join("new").exists(),
            "old event must not continue through the replacement"
        );
        owner.fire(HookEvent::new(PANE_EXIT, []));
        wait_for(&tmp.path().join("new")).await;
        owner.replace(HookCatalog::default(), tmp.path()).await;
    });
}
