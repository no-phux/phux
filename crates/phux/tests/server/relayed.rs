//! A computer without an address is reached through a relay, by the commands
//! that a person uses for it.

use std::error::Error;
use std::io::{BufRead as _, BufReader};
use std::process::{Child, Stdio};

use serde_json::Value;

use crate::line::{Computer, named};
use crate::paired;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const ROUTE: &str = "a-route";

struct Relay {
    child: Child,
    addr: String,
}

impl Drop for Relay {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Relay {
    fn runs(at: &Computer) -> Tested<Self> {
        let mut command = at.command(&["relay", "run", "--listen", "127.0.0.1:0"]);
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut says = BufReader::new(child.stderr.take().ok_or("no words")?).lines();
        let addr = says.by_ref().map_while(Result::ok).find_map(|line| {
            let rest = line.split_once("listening on ")?.1.to_owned();
            rest.split_whitespace().next().map(str::to_owned)
        });
        // It must never wait for someone to read the rest.
        std::thread::spawn(move || says.map_while(Result::ok).for_each(drop));
        let addr = addr.unwrap_or_default();
        Ok(Self { child, addr })
    }
}

fn text<'a>(of: &'a Value, key: &str) -> Tested<&'a str> {
    Ok(of[key].as_str().ok_or_else(|| format!("no {key}: {of}"))?)
}

#[test]
fn a_computer_is_reached_through_a_relay() -> Tested {
    let (between, far, near) = (Computer::new()?, Computer::new()?, Computer::new()?);
    let made = between.phux(&["relay", "pair", "--route", ROUTE, "--json"])?;
    let made = made.json();
    let relay = Relay::runs(&between)?;
    assert_ne!(relay.addr, "", "it did not say where it listens");

    let mut server = far.starts(&["--session", "work"])?;
    let pin = text(&made, "cert_fingerprint")?;
    let connect = ["relay", "connect", &relay.addr, "--cert-fingerprint", pin];
    let connect = far.command(&[&connect[..], &["--json"]].concat());
    let token = format!("{}\n", text(&made, "token")?);
    let up = paired::output_with_stdin(connect, token.as_bytes());
    assert!(up.status.success(), "{up:?}");
    let up: Value = serde_json::from_slice(&up.stdout)?;
    assert_eq!(up["tunnel"]["state"], "up", "{up}");
    assert_eq!(up["policy_set"], true, "{up}");

    let pair = ["pair", "--relay-route", ROUTE, "--name", "far", "--enroll"];
    let pair = [&pair[..], &["--json"]].concat();
    let pair = until("something to pair with", || {
        let said = far.phux(&pair).ok()?;
        (said.code == Some(0)).then(|| said.json())
    });
    let link = text(&pair, "connect_link")?;
    let add = |name: &str| {
        let add = near.command(&["host", "add", name, "--code", "-", "--json"]);
        paired::output_with_stdin(add, link.as_bytes())
    };
    let added = add("far");
    assert!(added.status.success(), "{added:?}");
    let all = String::from_utf8([&added.stdout[..], &added.stderr].concat())?;
    for secret in ["enrollment_ticket", "token"] {
        assert!(!all.contains(text(&pair, secret)?), "it tells its {secret}");
    }
    let added: Value = serde_json::from_slice(&added.stdout)?;
    assert_eq!(added["enrollment"]["status"], "enrolled", "{added}");

    until("its sessions", || {
        let said = near.phux(&["ls", "--json", "--remote", "far"]).ok()?;
        (said.code == Some(0) && named(&said.json(), "work")).then_some(())
    });
    let said = near.phux(&["run", "far/@1", "echo", "from-afar"])?;
    assert!(said.out.contains("from-afar"), "{said:?}");

    // The link was for one.
    let again = add("again");
    assert!(!again.status.success(), "{again:?}");
    let why = String::from_utf8(again.stderr)?;
    assert!(why.contains("single-use ticket"), "{why}");
    let config = near.home.path().join(".config/phux/config.toml");
    assert!(!std::fs::read_to_string(config)?.contains("again"));
    far.stops()?;
    server.wait()?;
    Ok(())
}
