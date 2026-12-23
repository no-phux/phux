//! Shared integration harness contracts, run once in the service target.
use std::ffi::OsStr;

use crate::common::{
    AutoSpawnedServer, NO_UPDATE_CHECK_ENV, NO_UPDATE_CHECK_VALUE, ServerSpawn, ambient_phux_keys,
    is_ambient_phux_key, isolated_attach_command, phux_cmd,
};

#[test]
fn ambient_phux_keys_cover_the_service_manager_exports() {
    let keys = ambient_phux_keys();
    for key in [
        "PHUX_SOCKET",
        "PHUX_WS_TOKENS",
        "PHUX_WS_TLS_CERT",
        "PHUX_WS_TLS_KEY",
        "PHUX_SERVICE_MANAGED",
    ] {
        assert!(
            keys.contains(&key.into()),
            "{key} must be scrubbed so a suite run from a live pane cannot \
             touch the operator store"
        );
    }
}

#[test]
fn every_phux_prefixed_key_is_ambient() {
    for key in ["PHUX_WORKLOAD_CA_KEY", "PHUX_PROFILE", "PHUX_UPLOAD_DIR"] {
        assert!(is_ambient_phux_key(OsStr::new(key)), "{key}");
    }
    for key in [
        "HOME",
        "XDG_STATE_HOME",
        "MY_PHUX_THING",
        "PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE",
        NO_UPDATE_CHECK_ENV,
    ] {
        assert!(!is_ambient_phux_key(OsStr::new(key)), "{key}");
    }
}

#[test]
fn phux_cmd_disables_the_release_check() {
    assert_release_check_off(&phux_cmd("phux"));
}

#[test]
fn server_spawn_keeps_the_release_check_off_after_env_clear() {
    let socket = std::path::Path::new("unused.sock");
    let (cmd, _xdg, _home) = ServerSpawn::new("notice")
        .env_clear()
        .into_command(socket, |cmd| {
            cmd.env_clear();
            cmd.env("PATH", "/usr/bin:/bin");
        });
    assert_release_check_off(&cmd);
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`"]
fn server_guard_removes_its_private_socket_and_lock() {
    let server = ServerSpawn::new("lock-cleanup").start();
    let dir = server
        .socket
        .parent()
        .expect("socket directory")
        .to_path_buf();
    assert!(phux_config::socket::server_lock_path(&server.socket).is_file());
    drop(server);
    assert!(!dir.exists());
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`"]
fn resync_logging_is_opt_in_and_reloads_in_place() {
    let home = tempfile::tempdir().expect("log directory");
    let log = home.path().join("stderr");
    let server = ServerSpawn::new("resync-logs")
        .isolated_home()
        .start_with(|cmd| {
            cmd.env_remove("RUST_LOG");
            cmd.stderr(std::fs::File::create(&log).expect("server stderr"));
        });
    let pid = server.pid();
    let changes = || {
        std::fs::read_to_string(&log)
            .expect("read stderr")
            .matches("terminal resync logging changed")
            .count()
    };
    assert_eq!(changes(), 0);
    for (setting, count) in [("on", 1), ("off", 2)] {
        let mut edit = phux_cmd(crate::runner::phux_bin());
        edit.envs(server.isolated_home().env()).args([
            "config",
            "labs",
            "set",
            "resync-logs",
            setting,
        ]);
        crate::common::Out::of(&mut edit).ok();
        server.success(&["config", "reload"]);
        assert!(crate::common::eventually(
            std::time::Duration::from_secs(10),
            || changes() == count
        ));
        assert_eq!(server.json(&["status", "--json"])["pid"], pid);
    }
}

/// Off by default, on and off in place, and it says so in the log. A debug
/// build compares anyway, so this shows only that the choice arrives.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`"]
fn the_block_model_lab_reloads_in_place() {
    let home = tempfile::tempdir().expect("log directory");
    let log = home.path().join("stderr");
    let server = ServerSpawn::new("block-model")
        .isolated_home()
        .start_with(|cmd| {
            cmd.env_remove("RUST_LOG");
            cmd.stderr(std::fs::File::create(&log).expect("server stderr"));
        });
    let pid = server.pid();
    let changes = || {
        let log = std::fs::read_to_string(&log).expect("read stderr");
        log.matches("block model lab changed").count()
    };
    assert_eq!(changes(), 0);
    for (setting, count) in [("on", 1), ("off", 2)] {
        let mut edit = phux_cmd(crate::runner::phux_bin());
        edit.envs(server.isolated_home().env()).args([
            "config",
            "labs",
            "set",
            "block-model",
            setting,
        ]);
        crate::common::Out::of(&mut edit).ok();
        server.success(&["config", "reload"]);
        let wait = std::time::Duration::from_secs(10);
        let arrived = crate::common::eventually(wait, || changes() == count);
        assert!(arrived, "waited {wait:?} for the choice {setting}");
        assert_eq!(server.json(&["status", "--json"])["pid"], pid);
    }
}

/// `config reload` names the top-level sections that differ from the
/// config the server last applied: none until the file changes, then
/// only the edited one, once.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`"]
fn config_reload_names_the_sections_it_changed() {
    let server = ServerSpawn::new("reload-diff").isolated_home().start();
    let changed = || server.json(&["config", "reload", "--json"])["changed"].clone();
    assert_eq!(changed(), serde_json::json!([]));
    let mut edit = phux_cmd(crate::runner::phux_bin());
    edit.envs(server.isolated_home().env())
        .args(["config", "labs", "set", "resync-logs", "on"]);
    crate::common::Out::of(&mut edit).ok();
    assert_eq!(changed(), serde_json::json!(["labs"]));
    assert_eq!(changed(), serde_json::json!([]));
}

fn assert_release_check_off(cmd: &std::process::Command) {
    let value = cmd
        .get_envs()
        .find_map(|(key, value)| (key == NO_UPDATE_CHECK_ENV).then_some(value));
    assert_eq!(value, Some(Some(OsStr::new(NO_UPDATE_CHECK_VALUE))));
}

#[test]
fn the_idle_backstop_names_the_variable_the_server_reads() {
    let (key, value) = AutoSpawnedServer::IDLE_BACKSTOP;
    assert_eq!(key, phux::AUTO_SPAWN_IDLE_ENV);
    // The justfile's `AUTO_SPAWN_BACKSTOP` and docs/reference spell it
    // out, so a rename is a documentation change too, not a silent one.
    assert_eq!(key, "PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE");
    assert!(
        value
            .parse::<u64>()
            .is_ok_and(|secs| (1..=86_400).contains(&secs)),
        "the backstop must be in the range the server accepts: {value}"
    );
}

#[test]
fn attach_command_keeps_the_release_check_off_after_env_clear() {
    let config = tempfile::tempdir().expect("config");
    let command = isolated_attach_command(&["work"], config.path(), |_config, command| {
        command.env_clear();
        command.env("PATH", "/usr/bin:/bin");
    });
    assert_eq!(
        command.get_env(NO_UPDATE_CHECK_ENV),
        Some(OsStr::new(NO_UPDATE_CHECK_VALUE))
    );
}
