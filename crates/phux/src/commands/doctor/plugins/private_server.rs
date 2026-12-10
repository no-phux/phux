//! Exercise doctor's real loader/HELLO/observation/projection path on a private UDS.
use super::super::Status;
use super::*;
use std::time::Duration;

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

fn private_profile(test: impl FnOnce()) {
    const NAME: &str = "commands::doctor::plugins::private_server::doctor_private_server_path_reports_verified_link_then_unreachable_and_broken";
    if std::env::var("ACTIVATION_DOCTOR_UNIT_TEST").as_deref() == Ok(NAME) {
        test();
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    for (key, _) in
        std::env::vars_os().filter(|(key, _)| key.to_string_lossy().starts_with("PHUX_"))
    {
        command.env_remove(key);
    }
    let output = command
        .args(["--exact", NAME, "--nocapture"])
        .env("ACTIVATION_DOCTOR_UNIT_TEST", NAME)
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_DATA_HOME", home.path().join("data"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .env("XDG_RUNTIME_DIR", home.path().join("runtime"))
        .env("PHUX_PROFILE", "default")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn doctor_private_server_path_reports_verified_link_then_unreachable_and_broken() {
    private_profile(exercise_private_server);
}

fn exercise_private_server() {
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
    assert_eq!(live.status, Status::Pass, "{}", live.detail);
    assert!(live.detail.contains("1 linked"));
    assert!(!live.detail.contains("package unknown"));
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
