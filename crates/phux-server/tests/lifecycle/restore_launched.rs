//! A pane `phux launch` started from an enabled integration comes back
//! through that integration after a cold restart: resumed when the agent
//! reported its session, started fresh in its directory when it never did.
//! The relaunch and `phux restore --dry-run`'s plan say the same thing.
//!
//! The integration resolves from `$XDG_CONFIG_HOME`, so each test re-runs
//! itself in a child process with that variable set.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use phux_core::{Actor, ExitPolicy, LaunchSpec, ResourceKey, SessionLifetime, TerminalLaunch};
use phux_protocol::ids::{OperationId, Revision};
use phux_protocol::wire::frame::{Command as WireCommand, CommandResult, RESTORE_PLAN_KEY, Scope};
use phux_server::OrgStoreLocation;
use phux_server::org_store::{OrgStore, SqliteOrgStore};
use phux_server::state::{ServerState, TerminalTarget, fresh_org, now_stamp};
use phux_server_testkit::{
    SOCKET_CONNECT_DEADLINE, join_after_shutdown, read_metadata, run_local, spawn_server_with,
    wait_for_socket,
};

const CHILD: &str = "PHUX_TEST_RESTORE_LAUNCHED_CHILD";

/// No `fresh_args`: like `OpenCode`, it mints its own session ids, so
/// `phux launch` records no provenance and only a reported `AgentSession`
/// knows the id.
const AGENT: &str = r#"schema_version = 1
id = "fake-agent"
display_name = "Fake Agent"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_FAKE_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]

[agent_identity]
name = "fakeprov"
kind = "fakeprov"

[launch]
command = ["/bin/sh", "${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
"#;

/// Re-run `name` with `XDG_CONFIG_HOME` pointing at a fresh plugin fixture.
fn isolated(name: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os(CHILD) {
        return Some(PathBuf::from(root));
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let plugin = root.join("plugin");
    std::fs::create_dir_all(plugin.join("integrations")).unwrap();
    std::fs::create_dir_all(root.join("phux")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(
        plugin.join("phux-plugin.toml"),
        "id = 'test.restore'\nname = 'Restore'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n",
    )
    .unwrap();
    std::fs::write(plugin.join("integrations/fake-agent.toml"), AGENT).unwrap();
    std::fs::write(
        plugin.join("agent.sh"),
        "printf 'args=%s id=%s cwd=%s\\n' \"$*\" \"$PHUX_FAKE_SESSION_ID\" \"$PWD\" > ran.tmp\n\
         mv ran.tmp ran\nexec sleep 60\n",
    )
    .unwrap();
    std::fs::write(
        root.join("phux/config.toml"),
        format!(
            "[[plugins]]\nmanifest = {:?}\n",
            plugin.join("phux-plugin.toml").to_str().unwrap()
        ),
    )
    .unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, root)
        .env("XDG_CONFIG_HOME", root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated restore test failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    None
}

/// The previous run: one pane started the way `phux launch fake-agent`
/// starts it (the template's argv in the workspace, no provenance), and,
/// when the agent reported one, its `AgentSession` naming `native_id`.
/// Then a crash: the state is dropped with nothing torn down.
fn crashed_run(store: &Path, work: &Path, native_id: Option<&str>) -> ResourceKey {
    let resolved = phux_plugin::resolve_launch(
        &phux_config::loader::config_path(),
        "fake-agent",
        &[],
        work,
        phux_plugin::LaunchMode::Terminal,
    )
    .unwrap();
    let mut gone = Command::new("sleep").arg("300").spawn().unwrap();
    let identity =
        phux_server::reconcile::proc_identity(i32::try_from(gone.id()).unwrap()).unwrap();
    gone.kill().unwrap();
    gone.wait().unwrap();

    let mut state = ServerState::new();
    let org = fresh_org(state.instance_id(), now_stamp());
    state.install_org(Box::new(SqliteOrgStore::open(store).unwrap()), org, false);
    state.persist_first_start().unwrap();
    let (_, pane) = state
        .create_terminal(
            TerminalTarget::NewSession {
                name: "work",
                lifetime: SessionLifetime::Persistent,
            },
            TerminalLaunch {
                argv: resolved.argv,
                cwd: Some(resolved.cwd),
                ..TerminalLaunch::default()
            },
            ExitPolicy::Remove,
            &Actor::owner(),
        )
        .unwrap();
    state.activation_started(state.activation_token(pane).unwrap(), Some(identity));
    if let Some(native_id) = native_id {
        state
            .create_child(
                pane,
                phux_core::NewResource::child(
                    LaunchSpec::Agent(phux_core::resource::AgentLaunch {
                        provider: "fakeprov".into(),
                        native_id: Some(native_id.into()),
                    }),
                    None,
                ),
                &Actor::owner(),
            )
            .unwrap();
    }
    let key = state.registry().resource_key(pane).unwrap();
    drop(state);
    key
}

fn revision(store: &Path, key: ResourceKey) -> Revision {
    let stored = SqliteOrgStore::open(store)
        .unwrap()
        .load()
        .unwrap()
        .unwrap();
    let record = stored.resources.iter().find(|r| r.key == key).unwrap();
    Revision::new(record.revision.get())
}

/// The file the agent writes in its working directory once it runs. The
/// server shares this thread, so the wait yields.
async fn ran(work: &Path) -> String {
    let path = work.join("ran");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the relaunched pane never ran the agent");
}

/// Restart on the crashed store, read the dry-run plan, relaunch the pane,
/// and return (the plan's entry for it, what the agent ran with).
fn restore(root: &Path, native_id: Option<&str>) -> (serde_json::Value, String) {
    let store = root.join("org.sqlite3");
    let work = root.join("work").canonicalize().unwrap();
    let key = crashed_run(&store, &work, native_id);
    let mut out = (serde_json::Value::Null, String::new());
    run_local(async {
        let mut plan = serde_json::Value::Null;
        let socket = root.join("phux.sock");
        let location = OrgStoreLocation::Path(store.clone());
        let (shutdown, handle) = spawn_server_with(socket.clone(), None, move |cfg| {
            cfg.org_store = location;
            // A relaunch runs the real program on a PTY.
            cfg.seed_with_pty = true;
        });
        let mut client = wait_for_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
        let value = read_metadata(&mut client, 1, Scope::Global, RESTORE_PLAN_KEY).await;
        if let Some(value) = value {
            let mut all: serde_json::Value = serde_json::from_slice(&value).unwrap();
            plan = all[key.to_string()].take();
        }
        let result = phux_server_testkit::command(
            &mut client,
            2,
            WireCommand::ResourceRelaunch {
                operation: OperationId::new([7; 16]).unwrap(),
                resource: phux_server::org_wire::resource_key(key).unwrap(),
                expected: revision(&store, key),
            },
        )
        .await;
        assert!(
            matches!(result, CommandResult::Accepted { .. } | CommandResult::Ok),
            "{result:?}"
        );
        let text = ran(&work).await;
        drop(client);
        join_after_shutdown(shutdown, handle).await;
        out = (plan, text);
    });
    out
}

#[test]
fn a_reported_session_never_falls_back_to_a_fresh_agent() {
    let Some(root) =
        isolated("restore_launched::a_reported_session_never_falls_back_to_a_fresh_agent")
    else {
        return;
    };
    let store = root.join("org.sqlite3");
    let work = root.join("work").canonicalize().unwrap();
    let key = crashed_run(&store, &work, Some("conv-7"));
    // The argv still matches the fresh template, but the integration no
    // longer provides this session's provider.
    std::fs::write(
        root.join("plugin/integrations/fake-agent.toml"),
        AGENT.replace("fakeprov", "replacement"),
    )
    .unwrap();
    run_local(async {
        let socket = root.join("phux.sock");
        let (shutdown, handle) = spawn_server_with(socket.clone(), None, move |cfg| {
            cfg.org_store = OrgStoreLocation::Path(store);
        });
        let mut client = wait_for_socket(&socket, SOCKET_CONNECT_DEADLINE).await;
        let value = read_metadata(&mut client, 1, Scope::Global, RESTORE_PLAN_KEY)
            .await
            .unwrap();
        let plan: serde_json::Value = serde_json::from_slice(&value).unwrap();
        let entry = &plan[key.to_string()];
        assert!(
            entry["refused"].as_str().unwrap().contains("cannot resume"),
            "{entry}"
        );
        assert!(entry.get("action").is_none());
        drop(client);
        join_after_shutdown(shutdown, handle).await;
    });
}

#[test]
fn a_launched_agent_resumes_its_reported_session_after_a_cold_restart() {
    let Some(root) = isolated(
        "restore_launched::a_launched_agent_resumes_its_reported_session_after_a_cold_restart",
    ) else {
        return;
    };
    let (plan, ran) = restore(&root, Some("conv-7"));
    let work = root.join("work").canonicalize().unwrap();
    assert_eq!(
        ran,
        format!("args=--resume conv-7 id=conv-7 cwd={}\n", work.display()),
        "resumed through the current template, in the pane's directory"
    );
    assert_eq!(
        plan["action"], "resume fake-agent session conv-7",
        "the dry run names what the relaunch did: {plan}"
    );
}

#[test]
fn a_launched_agent_that_never_reported_a_session_starts_fresh_in_its_directory() {
    let Some(root) = isolated(
        "restore_launched::a_launched_agent_that_never_reported_a_session_starts_fresh_in_its_directory",
    ) else {
        return;
    };
    let (plan, ran) = restore(&root, None);
    let work = root.join("work").canonicalize().unwrap();
    assert_eq!(ran, format!("args= id= cwd={}\n", work.display()));
    assert_eq!(
        plan["action"], "start fake-agent fresh: it reported no session to resume",
        "{plan}"
    );
}
