//! A QUIC attach restoring a persisted layout that names a dead pane.

use crate::{common, listeners, paired};

use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::layout::{ArrangementDoc, LayoutNode, SplitDir};
use phux_client::layout_ops::{LayoutOps, LayoutOpsError};
use phux_protocol::ids::ResourceId;

const SESSION: &str = "work";
const DEADLINE: Duration = Duration::from_secs(20);

const ATTACH_PTY: (u16, u16) = (100, 24);

const UNBOUND_TERMINAL: &str = "requires a live QUIC binding";

/// A real server on a private UDS plus a loopback QUIC listener, with every
/// directory it or a client reads or writes inside its isolated home.
struct QuicServer {
    inner: common::ServerGuard,
    quic: std::net::SocketAddr,
    enrolled: paired::Enrolled,
}

impl QuicServer {
    fn start() -> Self {
        let spawn = common::ServerGuard::builder("quic-restore")
            .env("SHELL", "/bin/sh")
            .isolated_home();
        let home = spawn.home();
        paired::write_paired_policy(&home.root().join("config/phux/config.toml"));
        let enrolled = paired::enroll_client(home.root(), |args, stdin| {
            let mut command = common::phux_cmd(crate::runner::phux_bin());
            command.envs(home.env()).args(args);
            paired::output_with_stdin(command, stdin)
        });
        let inner = spawn.start_with(|cmd| {
            cmd.args(["--quic", listeners::LOOPBACK_ANY_PORT]);
        });
        let quic =
            listeners::bound_listener_addr(&inner.socket, listeners::RemoteListenerTransport::Quic);
        Self {
            inner,
            quic,
            enrolled,
        }
    }

    fn command(&self, args: &[&str]) -> std::process::Output {
        self.inner.cmd(args).output().expect("run phux command")
    }

    fn seed_pane(&self) -> ResourceId {
        let snapshot = self.inner.json(&["snapshot", "--json", SESSION]);
        local_pane(&snapshot["pane"])
    }

    fn spawn_pane(&self) -> ResourceId {
        local_pane(&self.inner.json(&["spawn", "--json"])["terminal_id"])
    }

    /// `(cols, rows)` of the pane actor's own grid, or `None` once the pane
    /// is gone.
    fn pane_size(&self, pane: &ResourceId) -> Option<(u64, u64)> {
        let selector = format!("@{}", pane.local_id().expect("local pane"));
        let output = self.command(&["snapshot", "--json", &selector]);
        if !output.status.success() {
            return None;
        }
        let snapshot: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("snapshot --json is JSON");
        Some((
            snapshot["cols"].as_u64().expect("snapshot cols"),
            snapshot["rows"].as_u64().expect("snapshot rows"),
        ))
    }

    /// Kill `pane` from the CLI and wait until the server no longer has it.
    fn kill_pane(&self, pane: &ResourceId) {
        let selector = format!("@{}", pane.local_id().expect("local pane"));
        let output = self.command(&["kill", "--yes", &selector]);
        assert!(
            output.status.success(),
            "kill {selector}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        common::await_value(
            &format!("{selector} to exit"),
            DEADLINE,
            || self.pane_size(pane),
            Option::is_none,
        );
    }

    /// Save `workspace` as the session's arrangement, the way an attached
    /// TUI would have before the pane died.
    fn write_layout(&self, workspace: &ArrangementDoc) {
        common::runtime().block_on(async {
            let mut conn = Connection::connect(&self.inner.socket)
                .await
                .expect("connect layout writer");
            let session = common::session_id(&mut conn, SESSION).await;
            let mut ops = LayoutOps::new(&mut conn, session, 1);
            let read = ops.read().await.expect("read layout");
            ops.save(&read, workspace).await.expect("write layout");
        });
    }

    fn read_layout(&self) -> Result<ArrangementDoc, LayoutOpsError> {
        common::runtime().block_on(async {
            let mut conn = Connection::connect(&self.inner.socket).await?;
            let session = common::session_id(&mut conn, SESSION).await;
            let result = LayoutOps::new(&mut conn, session, 1).read().await;
            drop(conn);
            result
        })
    }

    fn wait_for_input(&self, client: &mut common::PtyAttach, pane: &ResourceId) {
        common::await_value(
            "raw input and the live pane's full content rect",
            DEADLINE,
            || {
                let painted = attached_screen(client);
                (client.terminal_is_cooked(), self.pane_size(pane), painted)
            },
            |(cooked, size, _)| !cooked && *size == Some(full_content_rect()),
        );
    }

    fn wait_for_layout(
        &self,
        client: &mut common::PtyAttach,
        description: &str,
        ready: impl Fn(&ArrangementDoc) -> bool,
    ) {
        common::await_value(
            description,
            DEADLINE,
            || {
                let painted = attached_screen(client);
                (self.read_layout().expect("persisted arrangement"), painted)
            },
            |(layout, _)| ready(layout),
        );
    }

    /// `phux attach --quic` to this server's listener on a PTY. Config and
    /// state both resolve inside the tempdir, so the attach never reads the
    /// real config or dials the running server.
    fn attach_over_quic(&self) -> common::PtyAttach {
        let addr = self.quic.to_string();
        let home = self.inner.isolated_home().env();
        let identity = self.enrolled.env();
        common::PtyAttach::start_dialing(&["--quic", &addr, SESSION], ATTACH_PTY, |_, command| {
            for (key, value) in home {
                if key != "XDG_CONFIG_HOME" {
                    command.env(key, value);
                }
            }
            for (key, value) in &identity {
                command.env(key, value);
            }
        })
    }
}

fn local_pane(id: &serde_json::Value) -> ResourceId {
    ResourceId::local(u32::try_from(id.as_u64().expect("pane id")).expect("pane id fits u32"))
}

fn tab_has_name(layout: &ArrangementDoc, index: usize, name: &str) -> bool {
    layout
        .groups
        .get(index)
        .is_some_and(|group| group.name.ends_with(name))
}

#[test]
fn a_tab_rename_is_observed_only_on_the_expected_tab() {
    let mut layout = ArrangementDoc::single(ResourceId::local(1));
    layout.groups[0].name = "first-job".into();
    layout.add_group("shell".into(), ResourceId::local(2));

    assert!(!tab_has_name(&layout, 1, "first-job"));
    layout.groups[1].name = "sh · first-job".into();
    assert!(tab_has_name(&layout, 1, "first-job"));
}

/// The content rect a default-config attach leaves for panes on
/// [`ATTACH_PTY`]: the sidebar's columns and the status bar and pane-title
/// rows come off the viewport (as `resize_e2e` pins for a UDS attach).
fn full_content_rect() -> (u64, u64) {
    let (cols, rows) = ATTACH_PTY;
    let sidebar = phux_config::SidebarCfg::default();
    let sidebar_width = if sidebar.width == 0 {
        (cols / 4).clamp(28, 40)
    } else {
        sidebar.width
    };
    (
        u64::from(cols) - u64::from(sidebar_width),
        u64::from(rows) - 2,
    )
}

#[test]
#[ignore = "spawns a real server with a QUIC listener and an attached PTY client; run in the e2e lane"]
fn quic_attach_survives_a_layout_naming_a_dead_pane() {
    let server = QuicServer::start();
    let live = server.seed_pane();
    let dead = server.spawn_pane();

    // The tree a TUI left behind before the pane died: the kill follows the
    // write, with no client attached to fold the dead leaf out.
    let mut layout = ArrangementDoc::single(live.clone());
    layout.groups[0].state.tree = Some(LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(LayoutNode::Leaf(live.clone())),
        right: Box::new(LayoutNode::Leaf(dead.clone())),
    });
    server.write_layout(&layout);
    server.kill_pane(&dead);

    let mut client = server.attach_over_quic();

    // With the dead leaf folded out, the live pane owns the whole content
    // rect; half of it would mean the dead leaf was still being laid out.
    server.wait_for_input(&mut client, &live);

    // The client re-persists the pruned tree: one leaf, the live pane.
    let live_leaf = LayoutNode::Leaf(live);
    server.wait_for_layout(
        &mut client,
        "a persisted layout without the dead pane",
        |layout| {
            layout.groups.len() == 1 && layout.groups[0].state.tree.as_ref() == Some(&live_leaf)
        },
    );
}

/// Read the transcript from a running attach with a live QUIC binding.
fn attached_screen(client: &mut common::PtyAttach) -> String {
    let running = client.is_running();
    let painted = client.painted();
    assert!(
        running && !painted.contains(UNBOUND_TERMINAL),
        "the QUIC attach did not survive restoring the layout (running: {running}):\n{painted}"
    );
    painted
}

#[test]
#[ignore = "spawns a real server with a QUIC listener and attached PTY clients; run in the e2e lane"]
fn quic_tui_created_tabs_survive_detach_and_reattach() {
    let server = QuicServer::start();
    let mut client = server.attach_over_quic();
    let seed = server.seed_pane();
    // Wait for the TUI's terminal mode as well as the pane resize before
    // sending a prefix chord. A cooked PTY can consume its control byte.
    server.wait_for_input(&mut client, &seed);
    for (count, name) in [(2, "first-job"), (3, "second-job")] {
        client.send(b"\x01c");
        server.wait_for_layout(&mut client, "a persisted new tab", |layout| {
            layout.groups.len() == count
        });
        client.send(format!("\x01,{name}\r").as_bytes());
        server.wait_for_layout(&mut client, &format!("the renamed tab {name}"), |layout| {
            tab_has_name(layout, count - 1, name)
        });
    }
    let before = server.read_layout().expect("saved tabs before detach");
    let members = server.inner.json(&["ls", "--json"])["terminals"].clone();
    client.send(b"\x01d");
    let status = client.wait_exit(DEADLINE);
    assert!(status.success(), "detach failed: {status}");
    drop(client);
    let mut restored = server.attach_over_quic();
    common::await_value(
        "both restored tab names on the reattached screen",
        DEADLINE,
        || attached_screen(&mut restored),
        |painted| painted.contains("first-job") && painted.contains("second-job"),
    );
    let after = server.read_layout().expect("restored arrangement");
    assert_eq!(before.groups, after.groups);
    assert_eq!(members, server.inner.json(&["ls", "--json"])["terminals"]);
}
