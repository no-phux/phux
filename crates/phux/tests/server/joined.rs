//! A computer that joined another one for mail and claims alone: it uses the
//! store there.

use std::error::Error;
use std::fs::File;
use std::net::UdpSocket;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::line::Computer;
use crate::paired;
use crate::server::until;

#[test]
fn it_has_its_mail_and_claims_at_its_hub() -> Result<(), Box<dyn Error>> {
    let (hub, far) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let at = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let log = hub.home.path().join("hub.log");
    let mut server = hub
        .command(&["server", "--session", "work", "--quic", &at])
        .stdout(Stdio::null())
        .env("RUST_LOG", "info")
        .stderr(File::create(&log)?)
        .spawn()?;
    until("its port", || {
        let status = hub.phux(&["status", "--json"]).ok()?;
        let status = (status.code == Some(0)).then(|| status.json())?;
        status["remote_listeners"][0]["bound"]
            .as_bool()?
            .then_some(())
    });
    let mut other = far.starts(&["--session", "work"])?;

    let ticket = ["host", "ticket", "box", "--mail-only", "--hub", &at];
    let ticket = hub.phux(&[&ticket[..], &["--json"]].concat())?;
    assert_eq!(ticket.code, Some(0), "{ticket:?}");
    let code = ticket.json()["join_code"]
        .as_str()
        .ok_or("no code")?
        .to_owned();
    let join = far.command(&["host", "join", "--mail-only", "-"]);
    let joined = paired::output_with_stdin(join, code.as_bytes());
    assert!(joined.status.success(), "{joined:?}");
    // A refusal says no more than that, and an older hub gives the same one
    // for a key that it can't read: a fresh code alone may not help.
    let join = far.command(&["host", "join", "--mail-only", "-"]);
    let again = paired::output_with_stdin(join, code.as_bytes());
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    let said = String::from_utf8(again.stderr)?;
    assert!(said.contains("a fresh code"), "{said}");
    assert!(said.contains("too old to read"), "{said}");

    far.does(&["claim", "take", "/there", "--as", "worker"])?;
    let listed = hub.phux(&["claim", "list", "--json"])?;
    assert_eq!(listed.json()["claims"][0]["holder"], "box/worker");
    let listed = far.phux(&["claim", "list", "--json"])?;
    assert_eq!(listed.json()["claims"][0]["path"], "/there");
    let mail = ["mail", "send", "box/worker", "-m", "hello", "-t", "one"];
    hub.does(&[&mail[..], &["--as", "boss"]].concat())?;
    let read = far.phux(&["mail", "read", "--as", "worker"])?;
    assert!(read.out.contains("hello"), "{read:?}");

    // Whoever waits for mail does so over an upgrade of the hub.
    let reached = || {
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        said.matches("satellite connected for mail").count()
    };
    let before = reached();
    let mut waits = far.command(&["mail", "wait", "--as", "worker", "--timeout", "90"]);
    let waits = waits
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    until("the wait at the hub", || (reached() > before).then_some(()));
    hub.does(&["upgrade"])?;
    let mail = ["mail", "send", "box/worker", "-m", "meanwhile", "-t", "one"];
    hub.does(&[&mail[..], &["--as", "boss"]].concat())?;
    let sent = Instant::now();
    let waited = waits.wait_with_output()?;
    assert!(waited.status.success(), "{waited:?}");
    let told = String::from_utf8(waited.stdout)?;
    assert_eq!(told.matches("> meanwhile").count(), 1, "{told}");
    // It hears of the upgrade by the silence, which is 30 s.
    assert!(sent.elapsed() < Duration::from_secs(60), "{sent:?}");
    let again = far.phux(&["mail", "wait", "--as", "worker", "--timeout", "0"])?;
    assert!(again.out.contains("no mail for worker"), "{again:?}");

    // Whoever is not let in hears that, and not that the way was lost.
    let known = hub.phux(&["workload", "list", "--json"])?.json();
    let id = known["credentials"][0]["credential_id"].as_str();
    hub.does(&["workload", "revoke", id.ok_or("no id")?])?;
    let said = far.phux(&["claim", "list"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("refused"), "{said:?}");
    let mail = ["mail", "send", "hub/boss", "-m", "late", "-t", "one"];
    let said = far.phux(&[&mail[..], &["--as", "worker"]].concat())?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("nothing was sent"), "{said:?}");
    assert!(!said.err.contains("reconcil"), "{said:?}");

    // The hook of an agent says how long it may take, also while the hub is silent.
    hub.stops()?;
    server.wait()?;
    let silent = UdpSocket::bind(&at)?;
    let said = far
        .command(&["claim", "list"])
        .env("PHUX_TIMEOUT", "1")
        .output()?;
    let said = String::from_utf8(said.stderr)?;
    assert!(said.contains("no answer within 1s"), "{said}");
    drop(silent);

    far.stops()?;
    other.wait()?;
    Ok(())
}
