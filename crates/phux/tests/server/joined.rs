//! A computer that joined another one for mail and claims alone: it uses the
//! store there.

use std::error::Error;
use std::net::UdpSocket;
use std::process::Stdio;

use crate::line::Computer;
use crate::paired;
use crate::server::until;

#[test]
fn it_has_its_mail_and_claims_at_its_hub() -> Result<(), Box<dyn Error>> {
    let (hub, far) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let at = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let mut server = hub
        .command(&["server", "--session", "work", "--quic", &at])
        // Its own address, and not those of the tailnet of this machine.
        .env("PHUX_NO_AUTO_LISTEN", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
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

    far.stops()?;
    hub.stops()?;
    other.wait()?;
    server.wait()?;
    Ok(())
}
