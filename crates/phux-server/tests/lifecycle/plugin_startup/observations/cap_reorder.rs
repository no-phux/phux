use super::*;

fn write_order(config: &Path, paths: &[PathBuf], order: &[usize]) {
    use std::fmt::Write as _;
    let mut text = String::new();
    for index in order {
        writeln!(
            text,
            "[[plugins]]\nmanifest = {:?}\nenabled = true",
            paths[*index].to_str().unwrap()
        )
        .unwrap();
    }
    std::fs::write(config, text).unwrap();
}

#[test]
fn moving_running_entry_beyond_cap_publishes_one_known_cap_skipped_fact() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let config = tmp.path().join("config.toml");
        let paths: Vec<_> = (0..9).map(|index| {
            let root = tmp.path().join(format!("code-{index}"));
            std::fs::create_dir(&root).unwrap();
            let path = root.join("phux-plugin.toml");
            std::fs::write(&path, format!("id = 'cap.{index}'\nname = 'Cap test'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n")).unwrap();
            path
        }).collect();
        write_order(&config, &paths, &[0, 1, 2, 3, 4, 5, 6, 7, 8]);
        let entries = phux_config::loader::load_from(&config).unwrap().plugins;
        let cfg = phux_server::plugin_startup::config_from(&config, &entries, tmp.path());
        let server = Running::boot(cfg.catalog, cfg.reload, None);
        let (stream, incarnation) = observer(&server).await;
        let source = CatalogSnapshot::load(&config, 0).unwrap();
        let initial = report_where(&server, &stream, &incarnation, &source, |report| {
            report.reload == ReloadStatus::Reconciled
                && report
                    .entries
                    .iter()
                    .filter(|entry| entry.status == Status::Running)
                    .count()
                    == 8
        })
        .await;
        assert_eq!(initial.entries.len(), 9);
        let old_pid = initial
            .entries
            .iter()
            .find(|entry| entry.plugin_id == "cap.0")
            .unwrap()
            .pid
            .unwrap();
        write_order(&config, &paths, &[8, 1, 2, 3, 4, 5, 6, 7, 0]);
        ring(&server).await;
        let source = CatalogSnapshot::load(&config, 0).unwrap();
        let reordered = report_where(&server, &stream, &incarnation, &source, |report| {
            report.generation > initial.generation && report.reload == ReloadStatus::Reconciled
        })
        .await;
        let current: Vec<_> = reordered
            .entries
            .iter()
            .filter(|entry| {
                entry.plugin_id == "cap.0" && entry.entry_id == "web" && entry.kind == "startup"
            })
            .collect();
        assert_eq!(current.len(), 1, "{:?}", reordered.entries);
        assert_eq!(current[0].status, Status::CapSkipped);
        assert!(current[0].pid.is_none());
        assert_eq!(reordered.entries.len(), 9);
        assert_eq!(
            reordered
                .entries
                .iter()
                .filter(|entry| entry.status == Status::Running)
                .count(),
            8
        );
        assert!(!alive(old_pid), "the capped owned process must be reaped");
        let observed = observe(&server, &stream, &incarnation, &source);
        let shared =
            phux_plugin::health::project_health(&source, None, None, Some(&observed)).unwrap();
        let capped = shared
            .plugins
            .iter()
            .find(|plugin| plugin.plugin_id.as_deref() == Some("cap.0"))
            .unwrap();
        assert_eq!(capped.runtime.len(), 1);
        assert_eq!(capped.runtime[0].activation.value, Some(Status::CapSkipped));
        assert_eq!(capped.runtime[0].observed.as_ref().unwrap().pid, None);
        drop(stream);
        server.stop().await;
    });
}
