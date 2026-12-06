//! Real captured legacy argv/context, rejected/accepted intent, and owned groups.
use super::*;

struct LegacyPackage {
    package: Package,
    original: String,
}
impl LegacyPackage {
    fn new(hold: bool, exit: i32) -> Self {
        let package = Package::new(Vec::new());
        let marker = package.dir.path().join("legacy.json");
        let script = r#"import json, os, subprocess, sys, time
from pathlib import Path
root = Path(__file__).parent
ready = root / 'descendant-ready'
code = "from pathlib import Path; import sys,time; Path(sys.argv[1]).write_text('ready'); time.sleep(3600)"
child = subprocess.Popen([sys.executable, '-c', code, str(ready)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
while not ready.exists(): time.sleep(.005)
context = json.loads(os.environ['PHUX_ACTION_CONTEXT'])
assert 'PHUX_PLUGIN_INVOCATION' not in os.environ
marker = Path(sys.argv[1])
temporary = marker.with_suffix('.tmp')
temporary.write_text(json.dumps({'label':sys.argv[2], 'parent':os.getpid(), 'descendant':child.pid, 'context':context}))
os.replace(temporary, marker)
while (root / 'legacy-hold').exists(): time.sleep(.005)
print('captured legacy output')
print('legacy failure stderr', file=sys.stderr)
sys.exit(int(sys.argv[3]))
"#;
        std::fs::write(package.dir.path().join("legacy.py"), script).unwrap();
        if hold {
            std::fs::write(package.dir.path().join("legacy-hold"), "hold").unwrap();
        }
        let marker = toml::Value::String(marker.display().to_string());
        let original = format!(
            r#"id = "test.native-tui"
name = "Captured legacy proof"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "run"
title = "Captured legacy proof"
shortcut = "ctrl+alt+f"
command = ["python3", "legacy.py", {marker}, "A", "{exit}"]
"#
        );
        std::fs::write(package.dir.path().join("phux-plugin.toml"), &original).unwrap();
        let config = std::fs::read_to_string(&package.config).unwrap();
        std::fs::write(
            &package.config,
            format!("{config}\n[keybindings.prefix-table]\nv = 'close-view'\n"),
        )
        .unwrap();
        Self { package, original }
    }
    fn marker(&self) -> std::path::PathBuf {
        self.package.dir.path().join("legacy.json")
    }
    fn facts(&self) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.marker()).unwrap()).unwrap()
    }
    fn pids(&self) -> [i32; 2] {
        let facts = self.facts();
        ["parent", "descendant"].map(|kind| i32::try_from(facts[kind].as_u64().unwrap()).unwrap())
    }
    fn replace_disk(&self, disabled: bool, invalid_sibling: bool) {
        std::fs::write(
            self.package.dir.path().join("phux-plugin.toml"),
            self.original.replace("\"A\"", "\"B\""),
        )
        .unwrap();
        let manifest = toml::Value::String(
            self.package
                .dir
                .path()
                .join("phux-plugin.toml")
                .display()
                .to_string(),
        );
        let mut config = format!(
            "[[plugins]]\nmanifest = {manifest}\nenabled = {}\n",
            !disabled
        );
        if invalid_sibling {
            config.push_str("[[plugins]]\nmanifest = 'missing-sibling.toml'\n");
        }
        std::fs::write(&self.package.config, config).unwrap();
    }
}
fn native_reload(state: &mut SessionLoop, path: &std::path::Path) -> bool {
    crate::attach::driver::config_ui::adopt_config_reload(
        &mut state.settings,
        &mut state.overlays,
        &mut state.sidebar_painter,
        path,
    )
}
fn alive(pid: i32) -> bool {
    // Signal zero only observes these recorded test-owned process IDs.
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}
async fn retired(pids: [i32; 2]) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while pids.into_iter().any(alive) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("shared owned parent and ordinary descendant retire");
}
async fn start(
    package: &LegacyPackage,
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
) {
    key(state, client, out, "C-A-f").await;
    drive(state, client, out, |_| package.marker().exists()).await;
    assert_eq!(package.facts()["label"], "A");
}

#[test]
fn portable_legacy_retains_captured_a_and_cancels_on_accepted_disable() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("legacy-intent.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = LegacyPackage::new(true, 0);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.package.install(&mut state);
        let generation = state.settings.catalog.generation;
        let anchor = state.mirror.focused_resource.as_ref().unwrap().to_string();
        package.replace_disk(false, true);
        assert!(!native_reload(&mut state, &package.package.config));
        key(&mut state, &mut client, &mut out, "Escape").await;
        start(&package, &mut state, &mut client, &mut out).await;
        assert_eq!(
            package.facts()["context"]["target"]["resource_handle"],
            anchor
        );
        assert_eq!(
            package.facts()["context"]["client"].as_u64(),
            state.own_client_id.map(|id| u64::from(id.get()))
        );
        let pids = package.pids();
        assert!(pids.into_iter().all(alive));
        package.replace_disk(true, true);
        assert!(!native_reload(&mut state, &package.package.config));
        state
            .dispatch_batch(&mut client, &mut out, state.sidebar(), Vec::new())
            .await
            .unwrap();
        assert_eq!(state.settings.catalog.generation, generation);
        assert!(!state.plugin_sessions.legacy.is_empty());
        assert!(
            pids.into_iter().all(alive),
            "rejected disable retains admitted A"
        );
        package.replace_disk(true, false);
        assert!(native_reload(&mut state, &package.package.config));
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        retired(pids).await;
        assert!(state.plugin_sessions.legacy.is_empty());
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_legacy_window_close_and_attach_drop_cancel_only_owned_groups() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("legacy-lifetime.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = LegacyPackage::new(true, 0);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.package.install(&mut state);
        start(&package, &mut state, &mut client, &mut out).await;
        let pids = package.pids();
        key(&mut state, &mut client, &mut out, "C-a").await;
        key(&mut state, &mut client, &mut out, "v").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        retired(pids).await;
        let second = LegacyPackage::new(true, 0);
        second.package.install(&mut state);
        start(&second, &mut state, &mut client, &mut out).await;
        let pids = second.pids();
        drop(state); // Native fallback Drop, while the original runtime stays alive.
        retired(pids).await;
        let (mut fresh, mut fresh_client, mut fresh_out) =
            Box::pin(open_target(&socket, "foreign")).await;
        assert!(!fresh.plugin_sessions.busy());
        key(&mut fresh, &mut fresh_client, &mut fresh_out, "C-a").await;
        assert!(fresh.settings.resolver.is_pending());
        drop((fresh, fresh_client, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_legacy_concurrent_actions_keep_independent_owned_groups() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("legacy-concurrent.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = LegacyPackage::new(true, 0);
        let other = package.package.dir.path().join("other.json");
        let path = toml::Value::String(other.display().to_string());
        std::fs::write(package.package.dir.path().join("phux-plugin.toml"), format!(
            "{}\n[[actions]]\nid = 'other'\ntitle = 'Other'\nshortcut = 'ctrl+alt+g'\ncommand = ['python3', 'legacy.py', {path}, 'OTHER', '0']\n", package.original,
        )).unwrap();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.package.install(&mut state);
        start(&package, &mut state, &mut client, &mut out).await;
        let first = package.pids();
        key(&mut state, &mut client, &mut out, "C-A-g").await;
        drive(&mut state, &mut client, &mut out, |_| other.exists()).await;
        let facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(other).unwrap()).unwrap();
        let second = ["parent", "descendant"]
            .map(|kind| i32::try_from(facts[kind].as_u64().unwrap()).unwrap());
        assert_eq!(
            state.plugin_sessions.legacy.len(),
            2,
            "new legacy work does not revoke unrelated admitted work"
        );
        assert!(first.into_iter().chain(second).all(alive));
        state.retire_extensions().await;
        retired(first).await;
        retired(second).await;
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_legacy_failure_completion_reaches_same_native_caller() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("legacy-failure.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = LegacyPackage::new(false, 7);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.package.install(&mut state);
        start(&package, &mut state, &mut client, &mut out).await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("exit code 7") && text.contains("legacy failure stderr"));
        retired(package.pids()).await;
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
