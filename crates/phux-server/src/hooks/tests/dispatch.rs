use super::*;

#[test]
fn fire_on_full_or_closed_queue_never_blocks_or_panics() {
    // Full queue: capacity 1, nothing draining. The second fire drops.
    let (tx, rx) = mpsc::channel::<HookEvent>(1);
    let dispatcher = HookDispatcher::from_sender(tx);
    let started = Instant::now();
    dispatcher.fire(HookEvent::new(PANE_EXIT, []));
    dispatcher.fire(HookEvent::new(PANE_EXIT, []));
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "fire must be non-blocking even when the queue is full",
    );
    // Closed queue: receiver gone. Fire is a logged no-op.
    drop(rx);
    dispatcher.fire(HookEvent::new(PANE_EXIT, []));
}

/// A config `run` hook executes with the event env and `PHUX_SOCKET`.
#[tokio::test(flavor = "current_thread")]
async fn dispatcher_executes_config_hook_with_env_injection() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("marker");
    let socket = dir.path().join("phux.sock");
    let command = format!(
        "printf '%s %s %s' \"$PHUX_EVENT\" \"$PHUX_TERMINAL_ID\" \"$PHUX_SOCKET\" > {}",
        marker.display()
    );
    let entry = HookEntry {
        when: BTreeMap::new(),
        action: Action::Parameterized(phux_config::ParamAction {
            action: "run".to_owned(),
            args: std::iter::once(("command".to_owned(), toml::Value::String(command))).collect(),
        }),
    };
    let catalog = HookCatalog {
        config_hooks: std::iter::once((AFTER_NEW_PANE.to_owned(), vec![entry])).collect(),
        plugin_events: Vec::new(),
    };

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let dispatcher = spawn_hook_dispatcher(catalog, Some(socket.clone()), None);
            dispatcher.fire(HookEvent::new(
                AFTER_NEW_PANE,
                [("terminal-id".to_owned(), "42".to_owned())],
            ));
            wait_for_file(&marker).await;
        })
        .await;
    let contents = std::fs::read_to_string(&marker).expect("marker written");
    assert_eq!(contents, format!("after-new-pane 42 {}", socket.display()));
}

/// Poll until `path` has content. The hook child writes it asynchronously, and
/// its shell makes the file before anything is in it.
async fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read(path).map_or(true, |text| text.is_empty()) {
        assert!(Instant::now() < deadline, "hook never wrote {path:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
