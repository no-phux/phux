//! What an attach brings here from another machine: the port behind a link,
//! and questions to this machine's ssh-agent.

use crate::common;
use crate::far_host_e2e::{DEADLINE, Far, SIZE, tmp};

use std::io::Write as _;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Longer than any question ignores a yes for.
const QUIET: Duration = Duration::from_millis(1300);

/// `phux attach --remote mini`, whose entry in the config here also has
/// `more`.
fn attached(
    far: &Far,
    more: &str,
    env: impl FnOnce(&mut portable_pty::CommandBuilder),
) -> common::PtyAttach {
    let args = ["--remote", "mini", "work"];
    let mut client = common::PtyAttach::start_dialing(&args, SIZE, |dir, command| {
        far.register(dir, "mini");
        std::fs::OpenOptions::new()
            .append(true)
            .open(dir.join("phux/config.toml"))
            .and_then(|mut config| config.write_all(more.as_bytes()))
            .expect("extend the entry");
        env(command);
    });
    far.types(&mut client, "first");
    client
}

fn listens(port: u16) -> bool {
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_link_to_a_port_of_another_machine_opens_once_the_port_is_here() {
    let far = Far::start("far-port");
    let bin = tmp();
    let log = bin.path().join("opened");
    for opener in ["open", "xdg-open"] {
        common::write_executable(
            bin.path().join(opener),
            format!("#!/bin/sh\necho \"$1\" >>'{}'\n", log.display()),
        );
    }
    let mut client = attached(&far, "", |command| {
        let path = std::env::var("PATH").expect("PATH");
        command.env("PATH", format!("{}:{path}", bin.path().display()));
        command.env("DISPLAY", ":0");
        for away in ["SSH_CONNECTION", "SSH_TTY", "PHUX_TERMINAL_ID"] {
            command.env_remove(away);
        }
    });
    // Free here now. Nothing has to answer on the other machine.
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let phux = crate::runner::phux_bin();
    client
        .send(format!("clear; '{phux}' open-url http://0.0.0.0:{port}/a; echo rc=$?\r").as_bytes());
    client.await_painted(&["Open a link?", "port from", "mini", "first."], DEADLINE);
    assert!(!listens(port), "forwarded before a yes");
    std::thread::sleep(QUIET);
    client.send(b"o");
    client.await_painted(&["rc=0"], DEADLINE);
    let opened = std::fs::read_to_string(&log).expect("what was opened");
    assert_eq!(opened, format!("http://localhost:{port}/a\n"));
    assert!(listens(port), "{}", client.painted());
    client.send(b"\x01d");
    assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
    assert!(
        common::eventually(DEADLINE, || !listens(port)),
        "the forward outlived the attach"
    );
}

/// An ssh-agent with one key, which is `key` in `dir`.
struct Agent(std::process::Child);

impl Agent {
    fn start(dir: &Path) -> Self {
        let key = dir.join("key");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "me@here", "-f"])
            .arg(&key)
            .status()
            .expect("ssh-keygen");
        assert!(made.success());
        let socket = dir.join("agent");
        let agent = Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&socket)
            .stdout(Stdio::null())
            .spawn()
            .expect("ssh-agent");
        let agent = Self(agent);
        let added = common::eventually(DEADLINE, || {
            Command::new("ssh-add")
                .arg("-q")
                .arg(&key)
                .env("SSH_AUTH_SOCK", &socket)
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        });
        assert!(added, "the agent took no key");
        agent
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_pane_of_another_machine_signs_with_a_key_of_this_one_after_a_yes() {
    let far = Far::start("far-agent");
    let dir = tmp();
    let _agent = Agent::start(dir.path());
    let mut client = attached(&far, "forward-agent = true\n", |command| {
        command.env("SSH_AUTH_SOCK", dir.path().join("agent"));
    });
    client.send(b"clear; ssh-add -l; echo listed=$?\r");
    client.await_painted(&["me@here", "listed=0"], DEADLINE);
    let public = dir.path().join("key.pub");
    let sign = format!("clear; ssh-add -T '{}'; echo signed=$?\r", public.display());

    // An Enter that was on its way is not a yes, and neither is one alone.
    client.send(sign.as_bytes());
    client.await_painted(&["Use your ssh key?", "SHA256:", "mini"], DEADLINE);
    client.send(b"\x1b[D\r");
    std::thread::sleep(QUIET);
    client.await_painted(&["Use your ssh key?"], DEADLINE);
    client.send(b"\r");
    client.await_painted(&["signed=1"], DEADLINE);

    client.send(sign.as_bytes());
    client.await_painted(&["Use your ssh key?"], DEADLINE);
    std::thread::sleep(QUIET);
    client.send(b"\x1b[D");
    std::thread::sleep(Duration::from_millis(200));
    client.send(b"\r");
    client.await_painted(&["signed=0"], DEADLINE);
    client.send(b"\x01d");
    assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
}
