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
    // It waits until the person asks for it.
    client.await_painted(&["Open a li"], DEADLINE);
    client.send(b"\x01q");
    client.await_painted(&["Open the link"], DEADLINE);
    client.send(b"\x1b[B\x1b[B\r");
    client.await_painted(
        &["Open a link?", "forwards that port", "mini first."],
        DEADLINE,
    );
    assert!(!listens(port), "forwarded before a yes");
    std::thread::sleep(QUIET);
    client.send(b"o");
    client.await_painted(&["rc=0"], DEADLINE);
    // Nobody waits for the opener.
    let opened = || std::fs::read_to_string(&log).unwrap_or_default();
    let opened = common::await_value("an opened link", DEADLINE, opened, |url| {
        url.ends_with('\n')
    });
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

/// What was painted once stays in what the client painted.
fn times_painted(client: &common::PtyAttach, phrase: &str) -> usize {
    client.painted().matches(phrase).count()
}

/// Have the pane list this machine's key, at the first try.
fn lists_the_key(client: &mut common::PtyAttach) {
    client.send(b"clear; ssh-add -l; echo listed=$?\r");
    client.await_painted(&["me@here", "listed=0"], DEADLINE);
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
    lists_the_key(&mut client);
    let public = dir.path().join("key.pub");
    let sign = format!("clear; ssh-add -T '{}'; echo signed=$?\r", public.display());

    // An Enter that was on its way is not a yes, and neither is one alone.
    client.send(sign.as_bytes());
    client.await_painted(&["Use your ssh key?", "SHA256:", "mini"], DEADLINE);
    client.send(b"\x1b[D\r");
    std::thread::sleep(QUIET);
    let painted = client.painted();
    assert!(
        !painted.contains("signed=1") && !painted.contains("signed=0"),
        "{painted}"
    );
    client.send(b"\r");
    client.await_painted(&["signed=1"], DEADLINE);

    let before = times_painted(&client, "Use your ssh key?");
    client.send(sign.as_bytes());
    let asked = common::eventually(DEADLINE, || {
        times_painted(&client, "Use your ssh key?") > before
    });
    assert!(asked, "asked once only:\n{}", client.painted());
    std::thread::sleep(QUIET);
    client.send(b"\x1b[D");
    std::thread::sleep(Duration::from_millis(200));
    client.send(b"\r");
    client.await_painted(&["signed=0"], DEADLINE);
    client.send(b"\x01d");
    assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
}

/// Nothing is offered unless the entry says so, and an agent that is not
/// there is said once. Either way the pane is told no at once.
#[test]
#[ignore = "spawns a real server and attached PTY clients; run in the e2e lane"]
fn no_agent_is_served_unasked_and_a_missing_one_holds_nothing_up() {
    let far = Far::start("far-no-agent");
    let dir = tmp();
    let _agent = Agent::start(dir.path());
    let mut noted = false;
    for (entry, socket, said) in [
        ("", "agent", None),
        ("forward-agent = false\n", "agent", None),
        (
            "forward-agent = true\n",
            "none",
            Some("ssh-agent not forwarded"),
        ),
    ] {
        let mut client = attached(&far, entry, |command| {
            command.env("SSH_AUTH_SOCK", dir.path().join(socket));
        });
        if let Some(said) = said {
            client.await_painted(&[said], DEADLINE);
        }
        client.send(b"clear; ssh-add -l; echo rc-$?-\r");
        // As typed it has `$?` where the number is.
        common::await_value(
            "a pane that is told no",
            Duration::from_secs(10),
            || client.painted(),
            |painted| painted.contains("rc-1-") || painted.contains("rc-2-"),
        );
        let painted = client.painted();
        assert!(!painted.contains("me@here"), "{painted}");
        assert!(!painted.contains("Use your ssh key?"), "{painted}");
        // The server says why, once in five minutes. That goes at a key, which
        // does nothing else.
        if !noted {
            client.await_painted(&["ssh key request not answered"], DEADLINE);
            client.send(b"\r");
            noted = true;
        }
        far.types(&mut client, "still");
        client.send(b"\x01d");
        assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
    }
}

/// The child of `parent` whose command line has `name` in it.
fn child_of(parent: u32, name: &str) -> Option<u32> {
    let found = Command::new("pgrep")
        .args(["-P", &parent.to_string(), "-f", name])
        .output()
        .expect("pgrep");
    String::from_utf8_lossy(&found.stdout)
        .lines()
        .next()?
        .parse()
        .ok()
}

fn runs(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn kill(pid: u32) {
    let killed = Command::new("kill").args(["-9", &pid.to_string()]).status();
    assert!(killed.is_ok_and(|status| status.success()), "kill {pid}");
}

/// The client has the agent served by a process of its own.
#[test]
#[ignore = "spawns a real server and attached PTY clients; run in the e2e lane"]
fn the_process_that_serves_the_agent_fails_safely_and_ends_with_the_client() {
    let far = Far::start("far-agent-dies");
    let dir = tmp();
    let _agent = Agent::start(dir.path());
    let start = || {
        let mut client = attached(&far, "forward-agent = true\n", |command| {
            command.env("SSH_AUTH_SOCK", dir.path().join("agent"));
        });
        lists_the_key(&mut client);
        let blood = child_of(client.pid(), " --agent").expect("the Blood client");
        let serving = child_of(blood, "agent-pipe").expect("what serves the agent");
        (client, blood, serving)
    };

    let (mut client, _, serving) = start();
    let public = dir.path().join("key.pub");
    client.send(format!("clear; ssh-add -T '{}'; echo signed=$?\r", public.display()).as_bytes());
    client.await_painted(&["Use your ssh key?"], DEADLINE);
    kill(serving);
    client.await_painted(&["signed=1"], Duration::from_secs(10));
    // The question would keep these keys for itself.
    far.types(&mut client, "still");
    client.send(b"\x01d");
    assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());

    let (client, blood, serving) = start();
    kill(blood);
    assert!(
        common::eventually(DEADLINE, || !runs(serving)),
        "it outlived the client"
    );
    drop(client);
}

/// A Blood client whose phux starts to serve the agent once `gate` is there.
fn blood_with_a_slow_agent(dir: &Path, gate: &Path) -> std::path::PathBuf {
    let client = common::terminal_client().into_string().expect("UTF-8 path");
    let phux = crate::runner::phux_bin();
    let (slow, wrapped) = (dir.join("slow-phux"), dir.join("bphux"));
    common::write_executable(
        &slow,
        format!(
            "#!/bin/sh\nif [ \"$1\" = agent-pipe ]; then\n  echo >>'{0}.asked'\n  \
             while [ ! -e '{0}' ]; do sleep 0.05; done\nfi\nexec '{phux}' \"$@\"\n",
            gate.display()
        ),
    );
    common::write_executable(
        &wrapped,
        format!(
            "#!/bin/sh\nPHUX_BIN='{}' exec '{client}' \"$@\"\n",
            slow.display()
        ),
    );
    wrapped
}

/// What a pane asks before the agent is served waits for it, and the attach
/// does not. When it is never served, the pane is told no in the end.
#[test]
#[ignore = "spawns a real server and attached PTY clients; run in the e2e lane"]
fn a_request_waits_for_an_agent_that_starts_late_and_is_refused_when_it_never_does() {
    let far = Far::start("far-agent-late");
    let dir = tmp();
    let _agent = Agent::start(dir.path());
    let public = dir.path().join("key.pub");
    for (gate, comes) in [("comes", true), ("never", false)] {
        let gate = dir.path().join(gate);
        let wrapped = blood_with_a_slow_agent(dir.path(), &gate);
        // This types in the pane already.
        let mut client = attached(&far, "forward-agent = true\n", |command| {
            command.env("SSH_AUTH_SOCK", dir.path().join("agent"));
            command.env("PHUX_BLOOD_TUI", wrapped);
        });
        let asked = gate.with_extension("asked");
        assert!(
            common::eventually(DEADLINE, || asked.exists()),
            "it is not started"
        );
        let sign = format!("clear; ssh-add -T '{}'; echo signed=$?\r", public.display());
        client.send(sign.as_bytes());
        if comes {
            std::thread::sleep(Duration::from_secs(1));
            let painted = client.painted();
            assert!(!painted.contains("signed=1"), "{painted}");
            std::fs::write(&gate, "").expect("let the agent start");
            client.await_painted(&["Use your ssh key?", "SHA256:"], DEADLINE);
            std::thread::sleep(QUIET);
            client.send(b"\x1b[D");
            std::thread::sleep(Duration::from_millis(200));
            client.send(b"\r");
            client.await_painted(&["signed=0"], DEADLINE);
        } else {
            client.await_painted(&["signed=1", "ssh-agent not forwarded"], DEADLINE);
            // Nor does a later one wait.
            client.send(b"clear; ssh-add -l; echo again-$?-\r");
            common::await_value(
                "a pane that is told no at once",
                Duration::from_secs(5),
                || client.painted(),
                |painted| painted.contains("again-1-") || painted.contains("again-2-"),
            );
        }
        client.send(b"\x01d");
        assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
    }
}
