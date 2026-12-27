use super::legacy_runtime::{WAITING, fixture, request, stopped, wait_file};
use phux_plugin::PluginActionError;
use std::time::Duration;

#[tokio::test]
async fn cancelling_before_legacy_worker_start_never_spawns_the_command() {
    let (directory, _config, admitted) = fixture("touch should-not-start; sleep 30");
    let mut action = phux_plugin::start_catalog_legacy_action(
        &admitted,
        &request(),
        directory.path().join("cancel.jsonl"),
    )
    .expect("start");
    action.cancel();
    assert!(matches!(
        action.finish().await,
        Err(PluginActionError::Cancelled)
    ));
    assert!(
        !admitted.manifests[0]
            .plugin_root
            .join("should-not-start")
            .exists()
    );
}

#[tokio::test]
async fn aborting_one_shot_future_keeps_the_worker_for_owned_cleanup() {
    let (_directory, _config, admitted) = fixture(WAITING);
    let root = admitted.manifests[0].plugin_root.clone();
    let task =
        tokio::spawn(async move { phux_plugin::run_catalog_action(&admitted, &request()).await });
    wait_file(&root.join("ready")).await;
    let pids = std::fs::read_to_string(root.join("owned.pids")).expect("recorded owned PIDs");
    task.abort(); // Only our own future; its endpoint Drop must cancel, not abort its child owner.
    assert!(task.await.expect_err("aborted caller").is_cancelled());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !stopped(&pids) {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn exact_legacy_stream_limits_complete_without_truncation_or_pipe_deadlock() {
    let script = format!(
        "head -c {} /dev/zero | tr '\\000' x; head -c {} /dev/zero | tr '\\000' y >&2",
        phux_plugin::legacy::MAX_LEGACY_STDOUT_BYTES,
        phux_plugin::legacy::MAX_LEGACY_STDERR_BYTES
    );
    let (_directory, _config, admitted) = fixture(&script);
    let output = phux_plugin::run_catalog_action(&admitted, &request())
        .await
        .expect("exact allowed capture");
    assert_eq!(
        output.stdout.len(),
        phux_plugin::legacy::MAX_LEGACY_STDOUT_BYTES
    );
    assert_eq!(
        output.stderr.len(),
        phux_plugin::legacy::MAX_LEGACY_STDERR_BYTES
    );
    assert!(output.stdout.bytes().all(|byte| byte == b'x'));
    assert!(output.stderr.bytes().all(|byte| byte == b'y'));
    assert_eq!(output.exit_code, Some(0));
}

#[test]
fn starter_failures_are_logged_once_without_spawning() {
    let (directory, _config, admitted) = fixture("touch should-not-start");
    let mut wrong = request();
    wrong.action_id = "absent".into();
    let log = directory.path().join("invalid.jsonl");
    assert!(matches!(
        phux_plugin::start_catalog_legacy_action_blocking(&admitted, &wrong, log.clone()),
        Err(PluginActionError::ActionNotFound { .. })
    ));
    let records = phux_plugin::run_log::read(&log).expect("prelaunch record");
    assert_eq!(records.len(), 1);
    assert!(records[0].error.is_some());
    let log = directory.path().join("runtime.jsonl");
    assert!(matches!(
        phux_plugin::start_catalog_legacy_action(&admitted, &request(), log.clone()),
        Err(PluginActionError::Io(_))
    ));
    let records = phux_plugin::run_log::read(&log).expect("missing runtime record");
    assert_eq!(records.len(), 1);
    assert!(records[0].error.is_some());
    assert!(
        !admitted.manifests[0]
            .plugin_root
            .join("should-not-start")
            .exists()
    );
}

#[test]
fn aborted_logged_call_keeps_its_worker_owned_cancellation_record() {
    const PROBE: &str =
        "legacy_edges::aborted_logged_call_keeps_its_worker_owned_cancellation_record";
    if std::env::var_os("LEGACY_LOG_ABORT_PROBE").is_none() {
        let state = tempfile::tempdir().expect("isolated log state");
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", PROBE])
            .env("LEGACY_LOG_ABORT_PROBE", "1")
            .env("XDG_STATE_HOME", state.path())
            .output()
            .expect("isolated logging probe");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("probe runtime")
        .block_on(async {
            let (_directory, _config, admitted) = fixture(WAITING);
            let root = admitted.manifests[0].plugin_root.clone();
            let task = tokio::spawn(async move {
                phux_plugin::run_catalog_action_logged(&admitted, &request()).await
            });
            wait_file(&root.join("ready")).await;
            let pids =
                std::fs::read_to_string(root.join("owned.pids")).expect("recorded owned PIDs");
            task.abort();
            assert!(task.await.expect_err("aborted caller").is_cancelled());
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            loop {
                let records = phux_plugin::run_log::read(&phux_plugin::run_log::default_path())
                    .expect("owned log");
                if stopped(&pids) && !records.is_empty() {
                    assert_eq!(records.len(), 1);
                    assert!(
                        records[0]
                            .error
                            .as_ref()
                            .expect("cancelled record")
                            .contains("cancelled")
                    );
                    break;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "cancellation must retain its worker-owned logger"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
}

#[test]
fn legacy_command_env_is_scrubbed_and_context_is_owned() {
    const PROBE: &str = "legacy_edges::legacy_command_env_is_scrubbed_and_context_is_owned";
    if std::env::var_os("LEGACY_ENV_PROBE").is_none() {
        // Child-only environment overrides: no process-global mutation in this test.
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", PROBE])
            .env("LEGACY_ENV_PROBE", "1")
            .env("PHUX_PLUGIN_INVOCATION", "/stale/other-invocation")
            .env("PHUX_PLUGIN_ROOT", "/stale/other-package")
            .env("PHUX_PLUGIN_STATE", "/stale/state")
            .env("PHUX_ACTION_CONTEXT", "stale-context")
            .env("PHUX_WS_TOKENS", "stale-owner-token")
            .env("PHUX_SOCKET", "/stale/owner.sock")
            .output()
            .expect("isolated environment probe");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let script = "test \"${PHUX_WS_TOKENS-unset}\" = unset || exit 33; printf '%s|%s|%s|%s|%s|%s' \"${PHUX_PLUGIN_INVOCATION-unset}\" \"$PHUX_PLUGIN_ROOT\" \"$PHUX_PLUGIN_STATE\" \"$PHUX_PLUGIN_ACTION_ID\" \"$PHUX_ACTION_CONTEXT\" \"$PHUX_SOCKET\"";
    let (directory, _config, admitted) = fixture(script);
    let mut captured = request();
    captured.context = captured
        .context
        .with_input(serde_json::json!({"tag":"captured"}));
    let output = phux_plugin::run_catalog_action_blocking(
        &admitted,
        &captured,
        directory.path().join("env.jsonl"),
    )
    .expect("captured env");
    assert_eq!(output.exit_code, Some(0));
    let fields: Vec<_> = output.stdout.split('|').collect();
    assert_eq!(fields.len(), 6);
    assert_eq!(fields[0], "unset");
    assert_eq!(
        fields[1],
        admitted.manifests[0].plugin_root.to_string_lossy()
    );
    assert_eq!(
        fields[2],
        phux_plugin::paths::default_plugin_state_dir("test.legacy").to_string_lossy()
    );
    assert_eq!(fields[3], "run");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(fields[4]).expect("captured JSON"),
        serde_json::to_value(&captured.context).expect("immutable context")
    );
    assert_eq!(fields[5], "/dev/null/phux-action.sock");
}

#[test]
fn busy_run_log_writers_do_not_hold_invocations_indefinitely() {
    let directory = tempfile::tempdir().expect("temp");
    let path = directory.path().join("runs.jsonl");
    let held = std::fs::File::create(&path).expect("log");
    held.lock().expect("hold writer lock");
    let record = phux_plugin::run_log::RunRecord::from_action(
        &request(),
        &Err(PluginActionError::ClientOnlyUnsupported),
    );
    let start = std::time::Instant::now();
    let error =
        phux_plugin::run_log::record_at(&path, &record).expect_err("bounded lock contention");
    assert!(error.contains("busy"), "{error}");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn legacy_blocking_bridge_keeps_captured_output_and_run_logging() {
    let (directory, config) = super::support::fixture("exit 0");
    let mut request = super::support::request();
    request.action_id = "legacy".into();
    let log = directory.path().join("legacy-runs.jsonl");
    let output = phux_plugin::run_configured_action_blocking(&config, &request, log.clone())
        .expect("legacy run");
    assert_eq!(output.exit_code, Some(0));
    let records = phux_plugin::run_log::read(&log).expect("log");
    assert_eq!(records.len(), 1);
    assert!(records[0].succeeded());
    assert_eq!(records[0].stdout, output.stdout);
}

#[tokio::test]
async fn an_action_has_a_state_directory_outside_its_package() {
    let (directory, config) = super::support::fixture("exit 0");
    let mut legacy = super::support::request();
    legacy.action_id = "legacy".into();
    let output = phux_plugin::run_configured_action(&config, &legacy)
        .await
        .expect("legacy");
    assert_eq!(output.exit_code, Some(0));
    let state = phux_plugin::paths::default_plugin_state_dir("test.stdio");
    assert_eq!(output.stdout, state.to_string_lossy());
    assert!(!state.starts_with(directory.path()));
    assert!(state.is_dir());
}
