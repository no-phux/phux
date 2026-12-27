//! Fixtures shared by the plugin suites: a private config/data home, a
//! deterministic `git`, the checked-in demo plugin, and a fixture manifest.

use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::common::Out;

pub const PLUGIN_ID: &str = "com.phux.demo.agent-tools";

pub fn repo_root() -> PathBuf {
    crate::runner::manifest_dir()
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

pub fn demo_xdg() -> PathBuf {
    repo_root().join("plugins/agent-tools/config")
}

/// A private `XDG_CONFIG_HOME`/`XDG_DATA_HOME` and a scratch directory that
/// every `phux` here runs in.
pub struct TestHome {
    _tmp: TempDir,
    pub xdg_config: PathBuf,
    pub xdg_data: PathBuf,
    pub scratch: PathBuf,
}

impl TestHome {
    pub fn new() -> Self {
        let tmp = TempDir::new().expect("tempdir");
        let scratch = tmp.path().join("scratch");
        std::fs::create_dir_all(&scratch).expect("create scratch dir");
        Self {
            xdg_config: tmp.path().join("config"),
            xdg_data: tmp.path().join("data"),
            scratch,
            _tmp: tmp,
        }
    }

    pub fn run(&self, args: &[&str]) -> (i32, String, String) {
        self.run_with(args, |_| {})
    }

    #[track_caller]
    pub fn run_ok(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run(args);
        assert_eq!(code, 0, "{stderr}");
        stdout
    }

    pub fn run_with(
        &self,
        args: &[&str],
        edit: impl FnOnce(&mut Command),
    ) -> (i32, String, String) {
        let mut cmd = self.command(args);
        edit(&mut cmd);
        Out::of(&mut cmd).into_parts()
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut cmd = crate::common::phux_cmd(crate::runner::phux_bin());
        cmd.env("XDG_CONFIG_HOME", &self.xdg_config)
            .env("XDG_DATA_HOME", &self.xdg_data)
            .env("XDG_STATE_HOME", self.scratch.join("state"))
            .env("XDG_RUNTIME_DIR", self.scratch.join("runtime"))
            .env("PHUX_PROFILE", "default")
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(&self.scratch)
            .args(args);
        cmd
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.xdg_data.join("phux").join("plugins")
    }

    pub fn plugin_state(&self, id: &str) -> PathBuf {
        phux_plugin::paths::plugin_state_dir(&self.scratch.join("state/phux"), id)
    }

    pub fn installed_dir(&self, id: &str) -> PathBuf {
        let lock: toml::Value =
            toml::from_str(&std::fs::read_to_string(self.lockfile()).unwrap()).unwrap();
        let entry = lock["plugin"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"].as_str() == Some(id))
            .unwrap();
        self.plugins_dir()
            .join(entry["directory"].as_str().unwrap())
    }

    pub fn config_toml(&self) -> PathBuf {
        self.xdg_config.join("phux").join("config.toml")
    }

    pub fn lockfile(&self) -> PathBuf {
        self.plugins_dir().join("plugins.lock")
    }
}

/// `git -C repo <args...>` with a fixed identity; must succeed.
pub fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=Test",
        ])
        .args(args)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} should succeed");
}

pub fn commit_all(repo: &Path, message: &str) {
    git(repo, &["add", "."]);
    git(repo, &["commit", "--quiet", "-m", message]);
}

/// `git init` `repo` on `main`, commit its contents as `message`, and return
/// its `file://` URL.
pub fn init_repo(repo: &Path, message: &str) -> String {
    git(repo, &["init", "--quiet", "--initial-branch=main"]);
    commit_all(repo, message);
    format!("file://{}", repo.display())
}

/// A minimal installable plugin in `dir`: a manifest with one action, any
/// `build` table, and a payload file.
pub fn write_fixture_plugin(dir: &Path, id: &str, version: &str, min_phux: &str, build: &str) {
    std::fs::create_dir_all(dir).expect("create plugin dir");
    std::fs::write(
        dir.join("phux-plugin.toml"),
        format!(
            r#"
id = "{id}"
name = "Install Fixture"
version = "{version}"
min_phux_version = "{min_phux}"

{build}

[[actions]]
id = "open"
title = "Open"
command = ["true"]
"#
        ),
    )
    .expect("write manifest");
    std::fs::write(dir.join("payload.txt"), "payload").expect("write payload");
}

#[cfg(unix)]
/// `phux server` on its own socket, with `home`'s config and state.
pub struct PrivateServer {
    child: std::process::Child,
    pub pid: u32,
    pub socket: PathBuf,
    pub tmp: TempDir,
}
#[cfg(unix)]
impl PrivateServer {
    pub fn start(home: &TestHome) -> Self {
        let tmp = tempfile::Builder::new()
            .prefix("phux-plugin-server-")
            .tempdir_in("/tmp")
            .unwrap();
        let socket = tmp.path().join("phux/phux2.sock");
        std::fs::create_dir(socket.parent().unwrap()).unwrap();
        let log = std::fs::File::create(tmp.path().join("server.log")).unwrap();
        let child = home
            .command(&[
                "server",
                "--no-seed",
                "--exit-after-idle",
                "120",
                "--socket",
                socket.to_str().unwrap(),
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id();
        Self {
            child,
            pid,
            socket,
            tmp,
        }
    }
    /// Where this server keeps what is its own.
    pub fn state(home: &TestHome) -> PathBuf {
        let all = home.scratch.join("state/phux.two/sockets");
        let mut all = std::fs::read_dir(all).expect("the state of a 2.0 server");
        all.next()
            .expect("one server")
            .expect("its directory")
            .path()
    }
    /// `phux plugin inspect --json` against this server.
    pub fn inspect(&self, home: &TestHome) -> serde_json::Value {
        let (code, output, err) = home.run_with(&["plugin", "inspect", "--json"], |cmd| {
            cmd.env("PHUX_SOCKET", &self.socket);
        });
        assert_eq!(code, 0, "{err}");
        serde_json::from_str(&output).unwrap()
    }
}
#[cfg(unix)]
impl Drop for PrivateServer {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(i32::try_from(self.pid).unwrap()),
            nix::sys::signal::Signal::SIGTERM,
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
