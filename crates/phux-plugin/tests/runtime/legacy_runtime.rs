use phux_plugin::catalog::{CatalogSnapshot, Contribution};
use phux_plugin::{
    LegacyAction, PluginActionError, PluginActionOutcome, PluginActionOutput, PluginActionRequest,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn package(root: &Path, name: &str, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = root.join(name);
    std::fs::create_dir_all(&path).expect("package");
    std::fs::write(path.join("probe.sh"), format!("#!/bin/sh\n{script}\n")).expect("script");
    std::fs::set_permissions(
        path.join("probe.sh"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("executable");
    std::fs::write(path.join("phux-plugin.toml"), "id='test.legacy'\nname='Legacy'\nversion='0.1.0'\nmin_phux_version='0.0.2'\n[[actions]]\nid='run'\ntitle='Run'\ncommand=['./probe.sh']\n").expect("manifest");
    path.canonicalize().expect("canonical root")
}

pub(super) fn fixture(script: &str) -> (tempfile::TempDir, PathBuf, CatalogSnapshot) {
    let directory = tempfile::tempdir().expect("fixture");
    let a = package(directory.path(), "a", script);
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "[[plugins]]\nmanifest={:?}\n",
            a.join("phux-plugin.toml").display().to_string()
        ),
    )
    .expect("config");
    let snapshot = CatalogSnapshot::load(&config, 1).expect("admitted snapshot");
    (directory, config, snapshot)
}

pub(super) fn request() -> PluginActionRequest {
    let mut request = super::session_runtime::request();
    request.plugin_id = "test.legacy".into();
    request.action_id = "run".into();
    request
}

async fn finish(action: &mut LegacyAction) -> Result<PluginActionOutput, PluginActionError> {
    tokio::time::timeout(Duration::from_secs(2), action.finish())
        .await
        .expect("bounded owned cleanup")
}

pub(super) fn stopped(pids: &str) -> bool {
    pids.split_whitespace().enumerate().all(|(index, pid)| {
        let output = std::process::Command::new("ps")
            .args(["-p", pid, "-o", "stat="])
            .output()
            .expect("inspect only recorded PID");
        let state = String::from_utf8_lossy(&output.stdout);
        state.trim().is_empty() || (index > 0 && state.trim_start().starts_with('Z'))
    })
}

pub(super) async fn wait_file(path: &Path) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn rejected_reload_cannot_replace_captured_legacy_command_or_root() {
    let (directory, config, admitted) = fixture("printf 'A|%s' \"$PWD\"");
    let a = admitted.manifests[0].plugin_root.clone();
    let b = package(directory.path(), "b", "printf B");
    std::fs::write(
        &config,
        format!(
            "[[plugins]]\nmanifest={:?}\n[[plugins]]\nmanifest='invalid-missing.toml'\n",
            b.join("phux-plugin.toml").display().to_string()
        ),
    )
    .expect("rejected replacement");
    assert!(
        CatalogSnapshot::load(&config, 2)
            .expect("rejected snapshot")
            .has_errors()
    );
    let output = phux_plugin::run_catalog_action(&admitted, &request())
        .await
        .expect("old admitted action");
    assert_eq!(output.stdout, format!("A|{}", a.display()));
    assert_eq!(output.cwd, a);
    assert_eq!(
        phux_plugin::run_configured_action(&config, &request())
            .await
            .expect("headless current config")
            .stdout,
        "B"
    );
    std::fs::write(&config, format!("[[plugins]]\nmanifest={:?}\nenabled=false\n[[plugins]]\nmanifest='invalid-missing.toml'\n", a.join("phux-plugin.toml").display().to_string())).expect("rejected disabled generation");
    assert!(
        CatalogSnapshot::load(&config, 3)
            .expect("rejected disabled snapshot")
            .has_errors()
    );
    assert!(matches!(
        phux_plugin::run_configured_action(&config, &request()).await,
        Err(PluginActionError::PluginDisabled(_))
    ));
    assert!(
        phux_plugin::run_catalog_action(&admitted, &request())
            .await
            .expect("retained action remains working")
            .stdout
            .starts_with("A|")
    );
    std::fs::remove_file(&config).expect("no config reread");
    std::fs::remove_file(a.join("phux-plugin.toml")).expect("no manifest reread");
    assert!(
        phux_plugin::run_catalog_action(&admitted, &request())
            .await
            .expect("exact captured declaration only")
            .stdout
            .starts_with("A|")
    );
}

#[test]
fn captured_blocking_bridge_keeps_legacy_output_status_and_log_shape() {
    let (directory, _config, admitted) =
        fixture("cat >/dev/null; printf 'a\\000b'; printf err >&2; exit 7");
    let log = directory.path().join("runs.jsonl");
    let output = phux_plugin::run_catalog_action_blocking(&admitted, &request(), log.clone())
        .expect("legacy command");
    assert_eq!(output.outcome, PluginActionOutcome::Completed);
    assert_eq!(output.exit_code, Some(7));
    assert_eq!(output.stdout, "a\0b");
    assert_eq!(output.stderr, "err");
    let records = phux_plugin::run_log::read(&log).expect("old reader");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stdout, output.stdout);
    assert_eq!(records[0].exit_code, Some(7));
    assert!(!records[0].succeeded());
}

#[tokio::test]
async fn captured_identity_and_projected_availability_are_validated() {
    let (_directory, _config, admitted) = fixture("printf should-not-run");
    let mut wrong = request();
    wrong.action_id = "absent".into();
    assert!(matches!(
        phux_plugin::run_catalog_action(&admitted, &wrong).await,
        Err(PluginActionError::ActionNotFound { .. })
    ));
    let mut malformed = admitted.clone();
    let Contribution::Action(action) = &mut malformed.entries[0].contribution else {
        panic!("action")
    };
    action.id = "different".into();
    assert!(matches!(
        phux_plugin::run_catalog_action(&malformed, &request()).await,
        Err(PluginActionError::CapturedIdentityMismatch)
    ));
    let mut unavailable = admitted.clone();
    unavailable.rows[0].unavailable_contributions.push(
        phux_plugin::catalog::ContributionId::action("test.legacy", "run"),
    );
    assert!(matches!(
        phux_plugin::run_catalog_action(&unavailable, &request()).await,
        Err(PluginActionError::UnsupportedPlatform)
    ));
    let mut stdio = admitted;
    stdio.manifests[0].actions[0].protocol = phux_config::plugin::ActionProtocol::StdioV1;
    stdio.entries[0].contribution = Contribution::Action(stdio.manifests[0].actions[0].clone());
    assert!(matches!(
        phux_plugin::run_catalog_action(&stdio, &request()).await,
        Err(PluginActionError::ClientOnlyUnsupported)
    ));
}

pub(super) const WAITING: &str = "sleep 30 & descendant=$!; printf '%s %s' \"$$\" \"$descendant\" > owned.pids; printf ready > ready; wait";

#[test]
fn sync_pollable_legacy_cancel_reaps_direct_child_and_owned_descendant() {
    let (directory, _config, admitted) = fixture(WAITING);
    let root = admitted.manifests[0].plugin_root.clone();
    let log = directory.path().join("cancel.jsonl");
    let mut invocation = request();
    invocation.timeout = None;
    let mut action =
        phux_plugin::start_catalog_legacy_action_blocking(&admitted, &invocation, log.clone())
            .expect("owned runtime bridge");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !root.join("ready").exists() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let pids = std::fs::read_to_string(root.join("owned.pids")).expect("recorded PIDs");
    action.cancel();
    assert!(action.is_retired());
    let result = loop {
        if let Ok(result) = action.try_finish() {
            break result;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(matches!(result, Err(PluginActionError::Cancelled)));
    assert!(stopped(&pids));
    let records = phux_plugin::run_log::read(&log).expect("cancel record");
    assert_eq!(records.len(), 1);
    assert!(
        records[0]
            .error
            .as_ref()
            .expect("cancellation error")
            .contains("cancelled")
    );
}

#[tokio::test]
async fn dropping_legacy_endpoint_cancels_without_a_runaway_reaper() {
    let (directory, _config, admitted) = fixture(WAITING);
    let root = admitted.manifests[0].plugin_root.clone();
    let log = directory.path().join("drop.jsonl");
    let action = phux_plugin::start_catalog_legacy_action(&admitted, &request(), log.clone())
        .expect("start");
    wait_file(&root.join("ready")).await;
    let pids = std::fs::read_to_string(root.join("owned.pids")).expect("owned PIDs");
    drop(action);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !stopped(&pids) {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    loop {
        let records = phux_plugin::run_log::read(&log).expect("drop log");
        if !records.is_empty() {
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
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn legacy_complete_retires_inherited_pipes_and_preserves_actual_exit() {
    let (directory, _config, admitted) = fixture(
        "sleep 30 & descendant=$!; printf '%s %s' \"$$\" \"$descendant\" > owned.pids; printf out; printf err >&2; exit 7",
    );
    let mut action = phux_plugin::start_catalog_legacy_action(
        &admitted,
        &request(),
        directory.path().join("exit.jsonl"),
    )
    .expect("start");
    let output = finish(&mut action).await.expect("actual legacy completion");
    assert_eq!(output.exit_code, Some(7));
    assert_eq!(output.outcome, PluginActionOutcome::Completed);
    assert_eq!(
        (output.stdout.as_str(), output.stderr.as_str()),
        ("out", "err")
    );
    assert!(stopped(
        &std::fs::read_to_string(admitted.manifests[0].plugin_root.join("owned.pids"))
            .expect("recorded PIDs")
    ));
}

#[tokio::test]
async fn legacy_stdout_and_stderr_limits_fail_closed() {
    for (stream, limit, redirect) in [
        ("stdout", phux_plugin::legacy::MAX_LEGACY_STDOUT_BYTES, ""),
        (
            "stderr",
            phux_plugin::legacy::MAX_LEGACY_STDERR_BYTES,
            ">&2",
        ),
    ] {
        let script = format!("head -c {} /dev/zero {redirect}; sleep 30", limit + 1);
        let (directory, _config, admitted) = fixture(&script);
        let mut action = phux_plugin::start_catalog_legacy_action(
            &admitted,
            &request(),
            directory.path().join("overflow.jsonl"),
        )
        .expect("start");
        let error = finish(&mut action).await.expect_err("bounded output");
        assert!(
            error
                .to_string()
                .contains(&format!("legacy {stream} exceeds")),
            "{error}"
        );
        assert!(action.is_retired());
    }
}

#[tokio::test]
async fn legacy_timeout_reaps_group_and_preserves_output_schema() {
    let (directory, _config, admitted) = fixture(WAITING);
    let mut invocation = request();
    invocation.timeout = Some(Duration::from_secs(1));
    let mut action = phux_plugin::start_catalog_legacy_action(
        &admitted,
        &invocation,
        directory.path().join("timeout.jsonl"),
    )
    .expect("start");
    let root = &admitted.manifests[0].plugin_root;
    wait_file(&root.join("ready")).await;
    let pids = std::fs::read_to_string(root.join("owned.pids")).expect("owned PIDs");
    let output = finish(&mut action).await.expect("structured timeout");
    assert_eq!(output.outcome, PluginActionOutcome::TimedOut);
    assert_eq!(output.exit_code, None);
    assert_eq!(output.schema_version, 1);
    assert!(stopped(&pids));
}
