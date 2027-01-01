use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use jiff::Timestamp;
use phux_config::machine_policy::MachinePolicy;
use phux_core::block::{BlockKey, HostKey};
use phux_edge::auth::TokenStore;
use phux_edge::workload::WorkloadPaths;
use serde_json::{Value, json};

use super::{Desk, LINE};

type Tested = Result<(), Box<dyn std::error::Error>>;

/// A computer of its own, whose administrator says `policy`.
struct Here {
    dir: tempfile::TempDir,
    desk: Desk,
}

impl Here {
    fn new(policy: &str) -> std::io::Result<Self> {
        let dir = tempfile::tempdir()?;
        let rules = dir.path().join("policy.toml");
        if !policy.is_empty() {
            std::fs::write(&rules, policy)?;
        }
        let paths = WorkloadPaths {
            ca_cert: dir.path().join("ca.pem"),
            ca_key: dir.path().join("ca.key"),
            registry: dir.path().join("workload-keys"),
        };
        let owner = rustix::process::getuid().as_raw();
        let policy = Box::new(move || MachinePolicy::read_from(&rules, owner));
        Ok(Self {
            dir,
            desk: Desk { paths, policy },
        })
    }

    fn tokens(&self) -> PathBuf {
        self.dir.path().join("tokens")
    }

    /// Ask it as the command line does: each line after the answer to the last.
    fn asks(&self, lines: &[Value]) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let (near, mut far) = UnixStream::pair()?;
        std::thread::scope(|scope| {
            let (said, heard) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let mut answers = BufReader::new(far.try_clone()?).lines();
                for line in lines {
                    writeln!(far, "{line}")?;
                    let Some(answer) = answers.next() else { break };
                    let _ = said.send(answer?);
                }
                std::io::Result::Ok(())
            });
            self.desk.answers(near)?;
            heard
                .iter()
                .map(|line| Ok(serde_json::from_str(&line)?))
                .collect()
        })
    }

    fn ask(&self, line: Value) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(self.asks(&[line])?.pop().unwrap_or_default())
    }

    fn mints(&self, ticket: &Value, guest: bool, confirm: bool) -> Value {
        json!({"mint": {"tokens": self.tokens(), "replace": null, "expires_in": null,
            "first_use_in": 600, "ticket": ticket, "guest": guest, "confirm": confirm}})
    }

    fn ticket(&self) -> Value {
        json!({"ticket": {"tokens": self.tokens(), "guest": null, "browser": false, "lasts": null}})
    }

    fn guest(&self) -> Value {
        let (host, block) = (HostKey::from_bytes([1; 16]), BlockKey::from_bytes([2; 16]));
        json!({"ticket": {"tokens": self.tokens(), "browser": false, "lasts": 3600, "guest":
            {"host": host, "block": block, "called": "@7", "may": "type", "name": "Ann"}}})
    }

    fn lets_in(&self, secret: &Value) -> Result<bool, Box<dyn std::error::Error>> {
        let secret = hex::decode(secret.as_str().unwrap_or_default())?;
        Ok(TokenStore::load(&self.tokens())?
            .authenticate(&secret)
            .is_some())
    }

    /// A device claims the newest ticket, `ago` seconds back: the server writes
    /// that into the store and waits for the answer there.
    fn is_claimed(&self, ago: i64) -> Tested {
        let path = self.desk.tickets();
        let mut file: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        let tickets = file["tickets"].as_array_mut().ok_or("no tickets")?;
        let ticket = tickets.last_mut().ok_or("no ticket")?;
        ticket["claim_code"] = "123456".into();
        ticket["used_at"] = (Timestamp::now().as_second() - ago).into();
        Ok(std::fs::write(&path, file.to_string())?)
    }

    /// A link that waits for a yes: its ticket and its bearer.
    fn confirms(&self) -> Result<(Value, Value), Box<dyn std::error::Error>> {
        let ticket = self.ask(self.ticket())?["id"].take();
        let made = self.ask(self.mints(&ticket, false, true))?;
        Ok((ticket, made))
    }

    fn answers(&self, ticket: &Value, approve: bool) -> Value {
        json!({"answer": {"tokens": self.tokens(), "ticket": ticket, "approve": approve}})
    }
}

#[test]
fn a_link_lets_nobody_in_until_its_claim_is_approved() -> Tested {
    for (approve, ago) in [(true, 0), (false, 0), (true, 3600)] {
        let here = Here::new("")?;
        let (ticket, made) = here.confirms()?;
        assert!(!here.lets_in(&made["token"])?);
        assert_eq!(here.ask(json!({"claims": null}))?, json!({"claims": []}));

        here.is_claimed(ago)?;
        let claims = here.ask(json!({"claims": null}))?;
        let claim = &claims["claims"][0];
        assert_eq!(
            (&claim["code"], &claim["ticket"]),
            (&json!("123456"), &ticket)
        );
        assert_eq!(
            (&claim["bearer"], &claim["approved"]),
            (&made["id"], &Value::Null)
        );

        // A yes that comes too late lets nobody in either.
        let is_in_time = ago == 0;
        let said = here.ask(here.answers(&ticket, approve))?;
        assert_eq!(said, json!({"answered": is_in_time}));
        assert_eq!(here.lets_in(&made["token"])?, approve && is_in_time);

        // The first answer stands.
        let again = here.ask(here.answers(&ticket, !approve))?;
        assert_eq!(again, json!({"answered": false}));
        assert_eq!(here.lets_in(&made["token"])?, approve && is_in_time);
    }
    Ok(())
}

#[test]
fn what_gives_a_way_in_is_refused_where_pairing_is_off() -> Tested {
    let here = Here::new("allow-pairing = false\n")?;
    let rotate = json!({"rotate": {"tokens": here.tokens(), "id": "a", "overlap": 0}});
    let yes = here.answers(&json!("t-1"), true);
    let mint = here.mints(&Value::Null, false, false);
    let all = [
        json!({"allowed": null}),
        here.ticket(),
        here.guest(),
        mint,
        rotate,
        yes,
    ];
    for said in here.asks(&all)? {
        assert_eq!(said["error"]["code"], "permission_denied", "{said}");
        assert_ne!(said["error"]["hint"], "", "{said}");
    }
    assert!(!here.tokens().exists() && !here.desk.tickets().exists());
    // What takes one away is not.
    let list = here.ask(json!({"list": {"tokens": here.tokens()}}))?;
    assert_eq!(list["credentials"], json!([]));
    let no = here.ask(here.answers(&json!("t-1"), false))?;
    assert_eq!(no["error"]["message"], "no device claimed that link");
    Ok(())
}

#[test]
fn a_guest_is_listed_and_ended_with_their_token() -> Tested {
    let here = Here::new("")?;
    let invited = here.ask(here.guest())?;
    let made = here.ask(here.mints(&invited["id"], true, false))?;
    assert_eq!(made["warnings"], json!([]));
    let list = json!({"list": {"tokens": here.tokens()}});
    let guest = here.ask(list)?["guests"][0].take();
    assert_eq!(
        (&guest["id"], &guest["bearer_id"]),
        (&invited["id"], &made["id"])
    );
    assert_eq!(
        (&guest["may"], &guest["called"]),
        (&json!("type"), &json!("@7"))
    );
    let revoke = json!({"revoke": {"tokens": here.tokens(), "id": invited["id"]}});
    let ended = here.asks(&[revoke.clone(), revoke])?;
    assert_eq!(
        (&ended[0]["kind"], &ended[0]["newly"]),
        (&json!("guest"), &json!(true))
    );
    assert_eq!(ended[1]["newly"], false);
    Ok(())
}

#[test]
fn a_link_that_is_not_finished_leaves_nothing() -> Tested {
    let here = Here::new("")?;
    let ticket = here.ask(here.ticket())?["id"].take();
    // What is no bearer can't be replaced.
    let mut mint = here.mints(&ticket, false, false);
    mint["mint"]["replace"] = "no bearer".into();
    let said = here.ask(mint)?;
    let why = said["error"]["message"].as_str().unwrap_or_default();
    assert!(why.starts_with("failed to mint token: "), "{said}");
    let revoke = json!({"revoke": {"tokens": here.tokens(), "id": ticket}});
    assert_eq!(here.ask(revoke)?, json!({"kind": "ticket", "newly": false}));

    // There is no claim to wait for without a ticket.
    let said = here.ask(here.mints(&Value::Null, false, true))?;
    assert!(said["error"]["message"].is_string(), "{said}");
    let list = here.ask(json!({"list": {"tokens": here.tokens()}}))?;
    assert_eq!(list["credentials"][0]["revoked"], true, "{list}");
    Ok(())
}

#[test]
fn a_bearer_is_rotated_and_revoked() -> Tested {
    let here = Here::new("")?;
    let made = here.ask(here.mints(&Value::Null, false, false))?;
    let id = &made["id"];
    let next = json!({"rotate": {"tokens": here.tokens(), "id": id, "overlap": 0}});
    let next = here.ask(next)?;
    assert_eq!((&next["id"], &next["generation"]), (id, &json!(2)));
    assert!(here.lets_in(&next["token"])? && !here.lets_in(&made["token"])?);
    let long = json!({"prune": {"tokens": here.tokens(), "unused_for": u64::MAX}});
    let revoke = json!({"revoke": {"tokens": here.tokens(), "id": id}});
    let said = here.asks(&[long, revoke])?;
    assert_eq!(said[0]["error"]["message"], "--unused-for is too long");
    assert_eq!(said[1], json!({"kind": "token", "durable": true}));
    assert!(!here.lets_in(&next["token"])?);
    Ok(())
}

#[test]
fn a_line_that_is_not_meant_ends_it_without_a_word() -> Tested {
    let long = "x".repeat(usize::try_from(LINE)?);
    let more = r#"{"store": {"tokens": "/t", "more": 1}}"#;
    for line in [
        "{}\n",
        "\n",
        "{\"nope\": null}\n",
        "{\"claims\": null}",
        more,
        &long,
    ] {
        let here = Here::new("")?;
        let (near, mut far) = UnixStream::pair()?;
        far.write_all(line.as_bytes())?;
        far.shutdown(std::net::Shutdown::Write)?;
        assert!(here.desk.answers(near).is_err(), "{line:.40}");
        let mut said = String::new();
        BufReader::new(far).read_line(&mut said)?;
        assert_eq!(said, "");
    }
    Ok(())
}
