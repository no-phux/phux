//! Somebody who is invited to one block, over the network.

use std::error::Error;
use std::net::{TcpListener, UdpSocket};
use std::process::Child;

use serde_json::Value;

use crate::devices::dials;
use crate::line::Computer;
use crate::paired;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// A server that others can pair with, and its own two sessions.
struct Host {
    here: Computer,
    server: Child,
    quic: String,
    web: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        let stopped = self.here.stops();
        let _ = self.server.wait();
        assert!(stopped.is_ok() || std::thread::panicking());
    }
}

impl Host {
    fn new() -> Tested<Self> {
        let here = Computer::new()?;
        paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
        here.does(&["workload", "authority", "--init"])?;
        let quic = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
        let web = TcpListener::bind("127.0.0.1:0")?.local_addr()?.to_string();
        let ways = ["--quic", &quic, "--listen", &web];
        let args = [&["server", "--session", "plan"][..], &ways].concat();
        let server = here.command(&args).env("PHUX_WS_SECURE", "1").spawn()?;
        let host = Self {
            here,
            server,
            quic,
            web,
        };
        until("the server", || {
            (host.here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
        });
        host.here
            .does(&["new", "--json", "-s", "secret", "--", "/bin/cat"])?;
        Ok(host)
    }

    fn invites(&self, args: &[&str]) -> Value {
        let args = [&["pair", "--json", "--only"][..], args].concat();
        until("a door to pair with", || {
            let said = self.here.phux(&args).ok()?;
            (said.code == Some(0)).then(|| said.json())
        })
    }

    /// The link that a person is given. On an address of this computer alone
    /// phux makes none.
    fn link(&self, pair: &Value) -> Tested<String> {
        let text = |key: &str| {
            pair[key]
                .as_str()
                .ok_or_else(|| format!("no {key}: {pair}"))
        };
        Ok(format!(
            "https://phux.sh/connect?url=wss://{}&quic=quic://{}&fp={}&ca={}#enroll={}&token={}",
            self.web,
            self.quic,
            text("cert_fingerprint")?,
            text("ca_fingerprint")?,
            text("enrollment_ticket")?,
            text("token")?,
        ))
    }

    fn guest(&self, id: &str) -> Tested<Value> {
        let listed = self.here.phux(&["pair", "ls", "--json"])?.json();
        let mut all = listed["guests"].as_array().ok_or("no guests")?.iter();
        let found = all.find(|guest| guest["id"] == id);
        Ok(found.ok_or("not in the list")?.clone())
    }
}

/// One link, one person, one block.
#[test]
fn a_guest_has_one_block_and_nothing_else() -> Tested {
    let host = Host::new()?;
    let ana = Computer::new()?;
    let asked = ["plan", "--may", "type", "--as", "Ana"];
    let pair = host.invites(&asked);
    assert_eq!(pair["only"]["may"], "type", "{pair}");
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    assert_eq!(host.guest(id)?["status"], "invited");
    let link = host.link(&pair)?;
    ana.does(&["host", "add", "box", "--code", &link])?;
    let again = Computer::new()?;
    let used = again.phux(&["host", "add", "box", "--code", &link])?;
    assert_ne!(used.code, Some(0), "the link works twice: {used:?}");
    let guest = host.guest(id)?;
    assert_eq!(guest["status"], "active", "{guest}");
    assert_eq!(guest["name"], "Ana (guest)");

    let listed = ana.phux(&["ls", "--json", "--remote", "box"])?;
    assert_eq!(listed.code, Some(0), "{listed:?}");
    assert!(listed.out.contains("plan"), "{listed:?}");
    assert!(!listed.out.contains("secret"), "{listed:?}");

    ana.does(&["send-keys", "box/@1", "echo from-$((40+2))", "Enter"])?;
    until("what she typed", || {
        let seen = ana.phux(&["snapshot", "box/@1"]).ok()?;
        seen.out.contains("from-42").then_some(())
    });
    for args in [
        &["snapshot", "box/@2"][..],
        &["send-keys", "box/@2", "x"],
        &["kill", "--yes", "box/@1"],
        &["rename", "box/@1", "mine"],
        &["run", "box/@2", "true"],
        &["new", "--json", "-s", "more", "--remote", "box"],
    ] {
        let said = ana.phux(args)?;
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
        assert!(!said.err.contains("Usage:"), "{args:?}: {said:?}");
    }
    let sessions = host.here.phux(&["ls", "--json"])?.out;
    assert!(!sessions.contains("more"), "{sessions}");

    // The token of the link is none without what was enrolled with it.
    let home = again.home.path();
    let config = home.join(".config/phux/config.toml");
    if !config.exists() {
        std::fs::create_dir_all(home.join(".config/phux"))?;
        std::fs::write(&config, "")?;
    }
    let token = home.join("token");
    std::fs::write(&token, pair["token"].as_str().ok_or("no token")?)?;
    let more = format!(
        "token-file = \"{}\"\ncert-fingerprint = \"{}\"\n",
        token.display(),
        pair["cert_fingerprint"].as_str().ok_or("no pin")?
    );
    dials(&config, "quic", &format!("quic://{}", host.quic), &more)?;
    dials(&config, "web", &format!("wss://{}", host.web), &more)?;
    for way in ["quic", "web"] {
        let said = again.phux(&["ls", "--json", "--remote", way])?;
        assert_ne!(said.code, Some(0), "{way}: {said:?}");
    }
    Ok(())
}

/// Who only looks does not type, and is out at once when it is taken back.
#[test]
fn a_guest_is_out_when_revoked_and_when_the_block_goes() -> Tested {
    let host = Host::new()?;
    let (ana, ben) = (Computer::new()?, Computer::new()?);
    let mut ids = Vec::new();
    for (one, name) in [(&ana, "Ana"), (&ben, "Ben")] {
        let pair = host.invites(&["plan", "--as", name]);
        one.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
        let typed = one.phux(&["send-keys", "box/@1", "x"])?;
        assert_ne!(typed.code, Some(0), "{typed:?}");
        ids.push(
            pair["enrollment_ticket_id"]
                .as_str()
                .ok_or("no id")?
                .to_owned(),
        );
    }
    // Each of them has a connection open when it ends.
    let mut watches = Vec::new();
    for one in [&ana, &ben] {
        let mut watch = one.command(&["watch", "--json", "--remote", "box"]);
        watches.push(watch.stdout(std::process::Stdio::null()).spawn()?);
        assert_eq!(one.phux(&["snapshot", "box/@1"])?.code, Some(0));
    }
    let is_out = |one: &Computer, watch: &mut Child| {
        until("the end of the connection", || watch.try_wait().ok()?);
        let said = one.phux(&["snapshot", "box/@1"])?;
        assert_ne!(said.code, Some(0), "{said:?}");
        Ok::<_, Box<dyn Error>>(())
    };
    host.here.does(&["pair", "revoke", &ids[0]])?;
    is_out(&ana, &mut watches[0])?;
    assert_eq!(host.guest(&ids[0])?["status"], "revoked");
    assert_eq!(host.guest(&ids[1])?["status"], "active");
    assert_eq!(ben.phux(&["snapshot", "box/@1"])?.code, Some(0));

    host.here.does(&["kill", "--yes", "@1"])?;
    is_out(&ben, &mut watches[1])?;
    until("the guest's end", || {
        (host.guest(&ids[1]).ok()?["status"] == "revoked").then_some(())
    });
    Ok(())
}

/// Another computer starts what the owner left in one block, as often as it
/// likes, and has nothing else.
#[test]
fn a_key_starts_what_the_owner_left_in_a_block() -> Tested {
    let host = Host::new()?;
    let ran = host.here.home.path().join("ran");
    let script = format!(
        "pwd >> {0}; echo work-$((40+2)); cd /; exit 3",
        ran.display()
    );
    let spawn = [
        "spawn", "--json", "--retain", "--", "/bin/sh", "-c", &script,
    ];
    let made = host.here.phux(&spawn)?;
    assert_eq!(made.code, Some(0), "{made:?}");
    let at = made.json()["block"]["at"]
        .as_str()
        .ok_or("no id")?
        .to_owned();
    let runs = || std::fs::read_to_string(&ran).unwrap_or_default();
    let ran_times = |times: usize| {
        until("so many runs", || {
            let all = runs();
            let all: Vec<_> = all.lines().collect();
            assert!(all.len() <= times, "{all:?}");
            assert!(all.iter().all(|folder| *folder == all[0]), "{all:?}");
            (all.len() == times).then_some(())
        });
    };
    ran_times(1);

    let gone = host
        .here
        .phux(&["pair", "--only", "@1", "--may", "start"])?;
    assert_ne!(gone.code, Some(0));
    assert!(gone.err.contains("--retain"), "{gone:?}");
    let pair = host.invites(&[&at, "--may", "start", "--as", "nightly"]);
    assert_eq!(pair["only"]["may"], "start", "{pair}");
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    let far = Computer::new()?;
    far.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    assert_eq!(host.guest(id)?["may"], "start");

    let there = format!("box/{at}");
    let starts = |more: &[&str]| far.phux(&[&["relaunch", "--json", &there][..], more].concat());
    let first = starts(&[])?;
    assert_eq!(first.code, Some(0), "{first:?}");
    ran_times(2);
    let run = first.json()["run"].as_u64().ok_or("no run")?;
    assert_eq!(run, 2, "{first:?}");
    let run = run.to_string();
    // It sees how that went.
    let waited = far.phux(&["resource", "wait", "--json", "--timeout", "20", &there])?;
    assert_eq!(waited.code, Some(0), "{waited:?}");
    assert_eq!(waited.json()["exit"]["status"], 3, "{waited:?}");
    let seen = far.phux(&["snapshot", &there])?;
    assert!(seen.out.contains("work-42"), "{seen:?}");

    // Who asks for the same run twice gets it once.
    let next = starts(&["--after", &run])?;
    assert_eq!(next.code, Some(0), "{next:?}");
    ran_times(3);
    let again = starts(&["--after", &run])?;
    assert_ne!(again.code, Some(0), "{again:?}");
    assert!(again.err.contains("ran_since"), "{again:?}");

    for args in [
        &["send-keys", &there, "x"][..],
        &["snapshot", "box/@1"],
        &["relaunch", "box/@1"],
        &["kill", "--yes", &there],
        &["spawn", "--json", "--remote", "box", "--", "/bin/true"],
        &["new", "--json", "-s", "more", "--remote", "box"],
    ] {
        let said = far.phux(args)?;
        assert_ne!(said.code, Some(0), "{args:?}: {said:?}");
        assert!(!said.err.contains("Usage:"), "{args:?}: {said:?}");
    }
    host.here.does(&["pair", "revoke", id])?;
    let ended = starts(&[])?;
    assert_ne!(ended.code, Some(0), "{ended:?}");
    ran_times(3);
    Ok(())
}
