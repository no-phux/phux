//! Two machines sharing one home (#2956), played by two servers that share
//! `XDG_STATE_HOME` but have their own runtime directory and machine
//! identity. Each keeps its own store, across a restart, and the first
//! keeps the shared directory in place.

use std::path::{Path, PathBuf};

use crate::common;

const PROFILE: &str = "shared-home-e2e";

struct Host {
    machine: &'static str,
    state: PathBuf,
    runtime: tempfile::TempDir,
}

impl Host {
    fn new(machine: &'static str, state: &Path) -> Self {
        // Short, so the socket path fits `sun_path`.
        let runtime = tempfile::Builder::new()
            .prefix("phux-sh-")
            .tempdir_in("/tmp")
            .expect("runtime dir");
        Self {
            machine,
            state: state.to_owned(),
            runtime,
        }
    }

    fn socket(&self) -> PathBuf {
        self.runtime
            .path()
            .join(format!("phux-{PROFILE}"))
            .join("phux2.sock")
    }

    fn phux(&self, args: &[&str]) -> common::Out {
        let (key, value) = common::AutoSpawnedServer::IDLE_BACKSTOP;
        common::Out::of(
            common::phux_cmd(crate::runner::phux_bin())
                .args(args)
                .env("XDG_STATE_HOME", &self.state)
                .env("XDG_RUNTIME_DIR", self.runtime.path())
                .env("PHUX_PROFILE", PROFILE)
                // Of 1.x. server2::shared_home has the same for 2.0.
                .env("PHUX_SOCKET", self.socket())
                .env("PHUX_TEST_MACHINE_ID", self.machine)
                .env(key, value),
        )
    }

    fn new_session(&self, name: &str) -> common::AutoSpawnedServer {
        let out = self.phux(&["new", "--empty", "--json", "-s", name]);
        let mut server = common::AutoSpawnedServer::new(crate::runner::phux_bin(), self.socket());
        assert!(out.success(), "{} new {name}: {out:?}", self.machine);
        server.capture_pid();
        server
    }

    fn sessions(&self) -> Vec<String> {
        let out = self.phux(&["ls", "--json"]);
        assert!(out.success(), "{} ls: {out:?}", self.machine);
        let mut names: Vec<String> = out.json()["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .map(|s| s["name"].as_str().expect("name").to_owned())
            .collect();
        names.sort();
        names
    }
}

#[test]
#[ignore = "spawns real phux servers; run via `just e2e`."]
fn two_machines_sharing_a_home_keep_their_own_sessions() {
    let xdg = common::XdgDirs::fresh("shared-home");
    let alpha = Host::new("host-a", &xdg.state);
    let beta = Host::new("host-b", &xdg.state);

    let a = alpha.new_session("alpha");
    let b = beta.new_session("beta");
    assert_eq!(alpha.sessions(), ["alpha"]);
    assert_eq!(beta.sessions(), ["beta"]);

    let shared = xdg.state.join(format!("phux-{PROFILE}"));
    assert_eq!(
        std::fs::read_to_string(shared.join("machine-id")).expect("identity"),
        "host-a\n"
    );
    assert!(shared.join("org/v1.sqlite3").is_file());
    assert!(shared.join("machines/host-b/org/v1.sqlite3").is_file());

    let doctor = beta.phux(&["doctor", "--json"]);
    assert!(
        doctor.stdout.contains("belongs to machine host-a"),
        "{}",
        doctor.stdout
    );

    // A restart of each finds its own records and nothing of the other's.
    drop(a);
    drop(b);
    let a = alpha.new_session("again");
    let b = beta.new_session("again");
    assert_eq!(alpha.sessions(), ["again", "alpha"]);
    assert_eq!(beta.sessions(), ["again", "beta"]);
    drop((a, b));
}
