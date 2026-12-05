//! Exercise doctor's real loader/HELLO/observation/projection path on a private UDS.
use super::super::Status;
use super::*;

struct Server {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<Result<(), phux_server::ServerError>>>,
}
impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn doctor_private_server_path_reports_live_unknown_package_then_unreachable_and_broken() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = tmp.path().join("phux-plugin.toml");
    std::fs::write(&manifest, "id = 'doctor.private'\nname = 'Doctor private'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n").unwrap();
    let config = tmp.path().join("config.toml");
    std::fs::write(
        &config,
        format!("[[plugins]]\nmanifest = {:?}\n", manifest.to_str().unwrap()),
    )
    .unwrap();
    let state = tmp.path().join("state");
    let socket = tmp.path().join("private.sock");
    let mut cfg = phux_server::ServerConfig::with_default_socket();
    cfg.socket_path.clone_from(&socket);
    let loaded = phux_config::loader::load_from(&config).unwrap();
    cfg.plugin_startup = Some(Box::new(phux_server::plugin_startup::config_from(
        &config,
        &loaded.plugins,
        &state,
    )));
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (ready, listening) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        phux_server::ServerRuntime::new(cfg, std::sync::Arc::new(phux_terminal::TerminalEngine))
            .overlay_detect(Vec::new)
            .on_listening(move |_| {
                let _ = ready.send(());
            })
            .run(async {
                let _ = stopped.await;
            })
    });
    let server = Server {
        stop: Some(stop),
        thread: Some(thread),
    };
    listening.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let live = loop {
        let check = check_at(&config, &state, &socket);
        if check
            .detail
            .contains("local server generation 1, reload Reconciled")
        {
            break check;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "real doctor never observed its private server: {}",
            check.detail
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(live.status, Status::Warn);
    assert!(live.detail.contains("package unknown"));
    assert!(live.detail.contains("frontend unknown"));
    drop(server);
    let unreachable = check_at(&config, &state, &socket);
    assert_eq!(unreachable.status, Status::Warn);
    assert!(unreachable.detail.contains("activation unknown"));
    std::fs::write(&manifest, "broken = [").unwrap();
    let broken = check_at(&config, &state, &socket);
    assert_eq!(broken.status, Status::Fail);
    assert!(broken.detail.contains("phux-plugin.toml"));
}
