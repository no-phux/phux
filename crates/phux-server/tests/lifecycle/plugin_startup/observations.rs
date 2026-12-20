//! End-to-end local evidence through a real private server and HELLO.
use super::*;

mod cap_reorder;
use phux_plugin::activation::{
    self, ActivationReport, ActivationStatus as Status, LiveObserver, Observation, ReloadStatus,
};
use phux_plugin::catalog::CatalogSnapshot;
use phux_protocol::wire::frame::FrameKind;
use phux_server_testkit::{hello, recv_typed, send_frame, wait_for_raw_socket};

fn write_source(config: &Path, manifest: &Path, enabled: bool) {
    std::fs::write(
        config,
        format!(
            "[[plugins]]\nmanifest = {:?}\nenabled = {enabled}\n",
            manifest.to_str().unwrap()
        ),
    )
    .unwrap();
}

fn manifest(path: &Path, body: &str) {
    let body = body.replace("[[events]]\n", "[[events]]\ntitle = 'Observed event'\n");
    std::fs::write(path, format!("id = 'observed'\nname = 'Observed'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n{body}")).unwrap();
}

async fn observer(server: &Running) -> (tokio::net::UnixStream, Vec<u8>) {
    let mut stream = wait_for_raw_socket(
        &server.tmp.path().join("phux.sock"),
        Duration::from_secs(10),
    )
    .await;
    send_frame(
        &mut stream,
        &hello(
            "activation-observer",
            phux_protocol::caps::ClientCapabilities::new()
                .with_layers(phux_protocol::caps::LayerSet::all()),
        ),
    )
    .await;
    let FrameKind::HelloOk { server_id, .. } = recv_typed(&mut stream).await.1 else {
        panic!("HELLO not acknowledged");
    };
    (stream, server_id)
}

fn observe(
    server: &Running,
    stream: &tokio::net::UnixStream,
    incarnation: &[u8],
    source: &CatalogSnapshot,
) -> Observation {
    activation::read_observation(
        &server.state,
        Some(&LiveObserver {
            socket: &server.tmp.path().join("phux.sock"),
            server_incarnation: incarnation,
            peer_pid: stream.peer_cred().unwrap().pid(),
            source,
        }),
    )
}

async fn report_where(
    server: &Running,
    stream: &tokio::net::UnixStream,
    incarnation: &[u8],
    source: &CatalogSnapshot,
    predicate: impl Fn(&ActivationReport) -> bool,
) -> ActivationReport {
    let mut found = None;
    assert!(
        wait_until(Duration::from_secs(10), || {
            if let Observation::Current(report) = observe(server, stream, incarnation, source)
                && predicate(&report)
            {
                found = Some(*report);
                return true;
            }
            false
        })
        .await,
        "matching observation never appeared: {:?}",
        observe(server, stream, incarnation, source)
    );
    found.unwrap()
}

async fn reenable_without_duplicates(
    server: &Running,
    stream: &tokio::net::UnixStream,
    incarnation: &[u8],
    config: &Path,
    source: &CatalogSnapshot,
    previous_pid: i32,
) {
    write_source(config, &source.rows[0].manifest_path, true);
    ring(server).await;
    let enabled = report_where(server, stream, incarnation, source, |report| {
        report.reload == ReloadStatus::Reconciled
            && report
                .entries
                .iter()
                .any(|entry| entry.status == Status::Running)
    })
    .await;
    assert_eq!(enabled.entries.len(), 1);
    let enabled_pid = enabled.entries[0].pid.unwrap();
    assert_ne!(enabled_pid, previous_pid);
    ring(server).await;
    let unchanged = report_where(server, stream, incarnation, source, |report| {
        report.generation > enabled.generation
    })
    .await;
    assert_eq!(unchanged.entries.len(), 1);
    assert_eq!(
        unchanged.entries[0].pid,
        Some(enabled_pid),
        "unchanged reload must not duplicate the sidecar"
    );
}

fn assert_disabled_shared(shared: &phux_plugin::health::HealthReport, root: &Path) {
    assert!(!shared.plugins[0].enabled);
    // Disabled rows lack canonical metadata; don't guess a per-row root.
    assert!(shared.plugins[0].runtime.is_empty());
    assert!(
        shared
            .server
            .value
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|entry| { entry.status == Status::Stopped && entry.plugin_root == root })
    );
}

#[test]
fn real_observer_sees_rejected_reload_retention_disable_and_foreign_child_survival() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let config = tmp.path().join("config.toml");
        let path = tmp.path().join("phux-plugin.toml");
        manifest(
            &path,
            "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n",
        );
        write_source(&config, &path, true);
        let entries = phux_config::loader::load_from(&config).unwrap().plugins;
        let cfg = phux_server::plugin_startup::config_from(&config, &entries, tmp.path());
        let server = Running::boot(cfg.catalog, cfg.reload, None);
        let (stream, incarnation) = observer(&server).await;
        let source = CatalogSnapshot::load(&config, 0).unwrap();
        let running = report_where(&server, &stream, &incarnation, &source, |report| {
            report
                .entries
                .iter()
                .any(|entry| entry.status == Status::Running)
        })
        .await;
        assert_eq!(running.reload, ReloadStatus::Reconciled);
        let observed = observe(&server, &stream, &incarnation, &source);
        let shared =
            phux_plugin::health::project_health(&source, None, None, Some(&observed)).unwrap();
        assert_eq!(
            shared.plugins[0].runtime[0].activation.value,
            Some(Status::Running)
        );
        assert!(shared.plugins[0].package.value.is_none());
        assert!(
            shared.frontend.value.is_none(),
            "a live sidecar observer is not a frontend observer"
        );
        let pid = running.entries[0].pid.unwrap();
        let mut foreign = tokio::process::Command::new("/bin/sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let foreign_pid = i32::try_from(foreign.id().unwrap()).unwrap();

        std::fs::write(&path, "broken = [").unwrap();
        ring(&server).await;
        let rejected = report_where(&server, &stream, &incarnation, &source, |report| {
            report.reload == ReloadStatus::Rejected
        })
        .await;
        assert_eq!(rejected.generation, running.generation);
        assert_eq!(rejected.entries[0].pid, Some(pid));
        assert!(alive(pid));
        let broken_source = CatalogSnapshot::load(&config, 0).unwrap();
        let observed = observe(&server, &stream, &incarnation, &broken_source);
        let shared =
            phux_plugin::health::project_health(&broken_source, None, None, Some(&observed))
                .unwrap();
        assert!(shared.server.value.is_none());
        assert_eq!(shared.plugins[0].validation.value, Some(false));
        assert!(!shared.errors.is_empty());
        assert!(matches!(
            observe(&server, &stream, &incarnation, &broken_source),
            Observation::Unknown { last: Some(_), .. }
        ));

        manifest(
            &path,
            "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n",
        );
        write_source(&config, &path, false);
        ring(&server).await;
        let disabled = CatalogSnapshot::load(&config, 0).unwrap();
        let retired = report_where(&server, &stream, &incarnation, &disabled, |report| {
            report.reload == ReloadStatus::Reconciled
                && report
                    .entries
                    .iter()
                    .any(|entry| entry.status == Status::Stopped)
        })
        .await;
        assert!(retired.generation > running.generation);
        let observed = observe(&server, &stream, &incarnation, &disabled);
        let shared =
            phux_plugin::health::project_health(&disabled, None, None, Some(&observed)).unwrap();
        assert_disabled_shared(&shared, &source.manifests[0].plugin_root);
        assert!(!alive(pid));
        assert!(
            alive(foreign_pid),
            "disable must not signal a foreign child"
        );
        reenable_without_duplicates(&server, &stream, &incarnation, &config, &source, pid).await;
        foreign.start_kill().unwrap();
        foreign.wait().await.unwrap();
        drop(stream);
        server.stop().await;
    });
}

#[test]
fn config_reload_replaces_live_hook_owner_and_disabling_removes_future_events() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let config = tmp.path().join("config.toml");
        let path = tmp.path().join("phux-plugin.toml");
        // `hook.pid` last, so waiting for it also waits for a whole `hook.state`.
        manifest(
            &path,
            "[[events]]\nid = 'notify'\non = 'after-new-pane'\ncommand = ['/bin/sh', '-c', 'echo old >> calls; echo \"$PHUX_PLUGIN_STATE\" > hook.state; echo $$ > hook.pid; exec /bin/sleep 30']\n",
        );
        write_source(&config, &path, true);
        let entries = phux_config::loader::load_from(&config).unwrap().plugins;
        let cfg = phux_server::plugin_startup::config_from(&config, &entries, tmp.path());
        let server = Running::boot(cfg.catalog, cfg.reload, None);
        let (mut stream, incarnation) = observer(&server).await;
        let source = CatalogSnapshot::load(&config, 0).unwrap();
        let initial = report_where(&server, &stream, &incarnation, &source, |report| {
            report
                .entries
                .iter()
                .any(|entry| entry.kind == "event" && entry.status == Status::Active)
        })
        .await;
        crate::common::create_seeded(&mut stream, 801, "hook-before", true).await;
        let pid = wait_pid(&tmp.path().join("hook.pid")).await;
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("hook.state"))
                .unwrap()
                .trim(),
            phux_plugin::paths::plugin_state_dir(&server.state, "observed")
                .to_str()
                .unwrap()
        );

        manifest(
            &path,
            "[[events]]\nid = 'notify'\non = 'after-new-pane'\ncommand = ['/bin/sh', '-c', 'echo new >> calls; touch new.done']\n",
        );
        ring(&server).await;
        let changed = CatalogSnapshot::load(&config, 0).unwrap();
        let replacement = report_where(&server, &stream, &incarnation, &changed, |report| {
            report.reload == ReloadStatus::Reconciled
        })
        .await;
        assert!(replacement.generation > initial.generation);
        assert!(
            !alive(pid),
            "old hook process must be reaped before reconciliation"
        );
        crate::common::create_seeded(&mut stream, 802, "hook-after", true).await;
        wait_file(&tmp.path().join("new.done")).await;
        assert_eq!(read_lines(&tmp.path().join("calls")), ["old", "new"]);

        write_source(&config, &path, false);
        ring(&server).await;
        let disabled = CatalogSnapshot::load(&config, 0).unwrap();
        report_where(&server, &stream, &incarnation, &disabled, |report| {
            report.reload == ReloadStatus::Reconciled && report.entries.is_empty()
        })
        .await;
        crate::common::create_seeded(&mut stream, 803, "hook-disabled", true).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(read_lines(&tmp.path().join("calls")), ["old", "new"]);
        drop(stream);
        server.stop().await;
    });
}

#[test]
fn invalid_initial_generation_cannot_partially_install_sidecars_or_hooks() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let config = tmp.path().join("config.toml");
        let path = tmp.path().join("phux-plugin.toml");
        let declarations = "[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n[[events]]\nid = 'notify'\non = 'after-new-pane'\ncommand = ['/bin/sh', '-c', 'touch activated']\n";
        manifest(
            &path,
            &format!(
                "{declarations}[[widgets]]\nid = 'broken'\nkind = 'text'\ntext = 'wrong option'\n"
            ),
        );
        write_source(&config, &path, true);
        let entries = phux_config::loader::load_from(&config).unwrap().plugins;
        let cfg = phux_server::plugin_startup::config_from(&config, &entries, tmp.path());
        let server = Running::boot(cfg.catalog, cfg.reload, None);
        let (mut stream, incarnation) = observer(&server).await;
        let empty = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
        let rejected = report_where(&server, &stream, &incarnation, &empty, |report| {
            report.reload == ReloadStatus::Rejected
        })
        .await;
        assert_eq!(rejected.generation, 0);
        assert!(rejected.entries.is_empty());
        assert!(rejected.rejected.unwrap().reason.contains("widget"));
        crate::common::create_seeded(&mut stream, 811, "rejected-hook", true).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !tmp.path().join("activated").exists(),
            "bad generation must not install its otherwise-valid hook"
        );
        manifest(&path, declarations);
        ring(&server).await;
        let source = CatalogSnapshot::load(&config, 0).unwrap();
        let accepted = report_where(&server, &stream, &incarnation, &source, |report| {
            report.reload == ReloadStatus::Reconciled
        })
        .await;
        assert_eq!(accepted.generation, 1);
        assert!(
            accepted
                .entries
                .iter()
                .any(|entry| entry.status == Status::Running)
        );
        assert!(
            accepted
                .entries
                .iter()
                .any(|entry| entry.status == Status::Active)
        );
        crate::common::create_seeded(&mut stream, 812, "accepted-hook", true).await;
        wait_file(&tmp.path().join("activated")).await;
        drop(stream);
        server.stop().await;
    });
}

#[test]
fn live_report_distinguishes_clean_exit_spawn_backoff_and_cap_skip() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let root = dir(tmp.path(), "plugin");
        let stopped = spec(&root, "clean", vec!["/usr/bin/true".into()], 1);
        let failing = spec(
            &root,
            "failed",
            vec!["/no/such/startup-executable".into()],
            1,
        );
        let skipped = spec(&root, "capped", vec!["/bin/sleep".into(), "30".into()], 1);
        let server = Running::boot(
            StartupCatalog {
                admitted: vec![stopped, failing],
                skipped_cap: vec![skipped],
                ..StartupCatalog::default()
            },
            None,
            None,
        );
        let (stream, incarnation) = observer(&server).await;
        let source = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
        let report = report_where(&server, &stream, &incarnation, &source, |report| {
            report
                .entries
                .iter()
                .any(|entry| entry.status == Status::Stopped)
                && report
                    .entries
                    .iter()
                    .any(|entry| entry.status == Status::Backoff)
        })
        .await;
        assert!(
            report
                .entries
                .iter()
                .any(|entry| entry.status == Status::CapSkipped && entry.pid.is_none())
        );
        let backoff = report
            .entries
            .iter()
            .find(|entry| entry.status == Status::Backoff)
            .unwrap();
        assert!(backoff.reason.contains("No such file"));
        assert!(backoff.retry_after_ms.is_some());
        drop(stream);
        server.stop().await;
    });
}
