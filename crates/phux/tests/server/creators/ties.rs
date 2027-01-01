//! What others may do with a program's block does not reach past it, whatever
//! they have that program say.

use std::error::Error;

use phux_core::block::BlockKey;
use serde_json::{Value, json};

use super::{block_id, declaration, list_done};
use crate::cli::{phux, with};
use crate::door::Door;
use crate::guests::Host;
use crate::line::Computer;
use crate::page::call;
use crate::page::guest::Host as Devices;
use crate::phone::Paired;
use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

const GOES_WITH: &str = "goes_with";

/// A program with three blocks in one session, all but one of them shared.
struct Rooms {
    door: Door,
    shared: Value,
    private: String,
    other: String,
}

fn declared() -> Value {
    let mut declared = declaration("acme.rooms");
    let flavor = &mut declared["flavors"][0];
    flavor["facts"]["can_be_bound_to"] = json!(true);
    flavor["methods"] = json!([{
        "name": GOES_WITH, "effect": "write", "need": {"verbs": ["organize"]},
        "names": {"arg": "block", "need": {"verbs": ["organize"]}, "ties": true},
        "timeout_ms": 30_000,
    }]);
    declared
}

impl Rooms {
    fn new(here: &Computer, session: &str) -> Self {
        let mut door = Door::open(&here.socket());
        let register = json!({"type": "creator_register", "declaration": declared()});
        door.send_line(&register.to_string());
        let ready = door.until_type("creator_ready");
        let rooms = [
            ("shared", "granted"),
            ("private", "owner_only"),
            ("other", "granted"),
        ];
        let [shared, private, other] = rooms.map(|room| {
            let (name, reach) = room;
            let announce = json!({
                "type": "block_announce", "generation": ready["generation"],
                "announce": {
                    "external": name, "flavor": "room", "name": name, "session": session,
                    "reach": reach,
                },
            });
            door.send_line(&announce.to_string());
            let said = door.until_type("block_announced");
            (block_id(&said), said["answer"]["ok"]["new"]["run"].clone())
        });
        door.send_line(&list_done(&ready));
        let shared = json!({
            "type": "block_rebind", "block": shared.0, "run": shared.1,
            "generation": ready["generation"],
        });
        Self {
            door,
            shared,
            private: private.0,
            other: other.0,
        }
    }

    fn rebinds(&mut self, to: &str) {
        let mut rebind = self.shared.clone();
        rebind["bound_to"] = json!(to);
        self.door.send_line(&rebind.to_string());
    }

    /// Why the shared one is not tied to the private one.
    fn ties(&mut self) -> String {
        let private = self.private.clone();
        self.rebinds(&private);
        self.door.until_type("refused")["why"].to_string()
    }
}

fn sees(who: &Computer, computer: &str) -> Result<(), Box<dyn Error>> {
    let listed = who.phux(&["ls", "--json", "--remote", computer])?;
    // In quotes, as a name is: a Mac's temporary folder is in `/private`.
    let is_right = listed.out.contains(r#""shared""#) && !listed.out.contains(r#""private""#);
    assert!(is_right, "{listed:?}");
    Ok(())
}

#[test]
fn a_block_that_a_guest_has_is_not_tied_to_one_they_have_not() -> Tested {
    let host = Host::new()?;
    let mut rooms = Rooms::new(&host.here, "plan");
    let listed = host.here.phux(&["ls", "--json", "--all"])?.out;
    assert!(listed.contains("shared"), "{listed}");
    let ana = Computer::new()?;
    let pair = host.invites(&["shared", "--may", "look", "--as", "Ana"]);
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    sees(&ana, "box")?;
    let why = rooms.ties();
    assert!(why.contains("others may reach"), "{why}");
    sees(&ana, "box")
}

#[test]
fn a_block_that_a_narrow_device_has_is_not_tied_to_one_it_has_not() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| {
        Ok("inventory,observe,input@host".to_owned())
    })?;
    crate::grants::joins(&paired)?;
    let mut rooms = Rooms::new(&paired.here, "work");
    sees(&paired.here, "near")?;
    let why = rooms.ties();
    assert!(why.contains("others may reach"), "{why}");
    sees(&paired.here, "near")?;
    drop(rooms);
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// Whoever has the method called may tie the two that they may arrange, and
/// nothing goes further on the program's word.
#[test]
fn a_call_ties_only_what_its_caller_may_arrange() -> Tested {
    let host = Devices::new(&["/no/such/browser".to_owned()])?;
    let mut rooms = Rooms::new(&host.here, "work");
    let shared: BlockKey = rooms.shared["block"].as_str().ok_or("no key")?.parse()?;
    let [private, other] = [&rooms.private, &rooms.other].map(|to| json!({"block": to}));
    let session = format!("@session:{}", host.session);

    let one = format!("*@resource:{shared}");
    let mut narrow = host.device("one block", &[&one, &format!("inventory,observe{session}")]);
    let mut wide = host.device("the session", &[&format!("*{session}")]);
    for (who, to) in [(&mut narrow, &other), (&mut wide, &private)] {
        assert!(call(who, shared, GOES_WITH, to).is_err(), "{to}");
    }
    assert!(rooms.door.is_quiet());

    let private = rooms.private.clone();
    let named = rooms.other.clone();
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| call(&mut wide, shared, GOES_WITH, &other));
        let heard = rooms.door.until_type("block_call");
        assert_eq!(heard["call"]["names"]["block"], named);
        rooms.rebinds(&private);
        rooms.door.until_type("refused");
        rooms.rebinds(&named);
        let answer = json!({
            "type": "block_result", "request": heard["request"],
            "answer": {"ok": {"format": "application/json", "bytes": "e30="}},
        });
        rooms.door.send_line(&answer.to_string());
        let answered = asked.join().map_err(|_| "no answer")?;
        assert_eq!(answered.map_err(|why| why.message)?, json!({}));
        Ok::<_, Box<dyn Error>>(())
    })?;
    // It ends with the one that it is tied to.
    host.here.does(&["kill", "--yes", &format!("^{named}")])?;
    let left = host.here.phux(&["ls", "--json", "--all"])?.out;
    assert!(
        !left.contains(r#""shared""#) && left.contains(r#""private""#),
        "{left}"
    );
    Ok(())
}

/// The pane that a program was started in is where it may tie its blocks to.
#[test]
fn a_program_ties_its_block_to_the_pane_that_it_runs_in() -> Tested {
    let server = Server::new();
    let [own, other] = ["own", "other"].map(|name| with(&server, name, &["sh"]));
    let keys = [&own, &other].map(|at| {
        let shown = phux(&server, &["resource", "show", "--json", at]).json();
        shown["block"]["id"].as_str().map(str::to_owned)
    });
    let [Some(own_key), Some(other_key)] = keys else {
        return Err(format!("no keys: {keys:?}").into());
    };
    let home = server.home.path();
    let register = json!({"type": "creator_register", "declaration": declared()});
    let announce = |external: &str, to: &str| {
        let announce = json!({
            "external": external, "flavor": "room", "session": "own", "bound_to": to,
        });
        json!({"type": "block_announce", "generation": 1, "announce": announce}).to_string()
    };
    // Its generation is the first, as nobody had that name before.
    let script = format!(
        "echo '{register}'\necho '{}'\necho '{}'\ngrep --line-buffered block_announced >{}\n",
        announce("a", &own_key),
        announce("b", &other_key),
        home.join("heard").display(),
    );
    std::fs::write(home.join("rooms"), script)?;
    let line = format!(
        "{} creator run -- sh {}",
        built("phux").display(),
        home.join("rooms").display()
    );
    phux(&server, &["send-keys", &own, &line, "Enter"]).ok();
    let heard = until("both answers", || {
        let heard = std::fs::read_to_string(home.join("heard")).ok()?;
        (heard.lines().count() == 2).then_some(heard)
    });
    let answers = heard.lines().map(serde_json::from_str);
    let answers = answers.collect::<Result<Vec<Value>, _>>()?;
    assert!(answers[0]["answer"]["ok"]["new"].is_object(), "{heard}");
    assert!(answers[1]["answer"]["failed"].is_object(), "{heard}");
    Ok(())
}

/// What a program calls no read takes the right to type, also where it asks
/// for less.
#[test]
fn who_only_looks_calls_nothing_that_changes_something() -> Tested {
    let host = Devices::new(&["/no/such/browser".to_owned()])?;
    let mut declared = declaration("acme.rooms");
    declared["flavors"][0]["methods"] = json!([{
        "name": "wipe", "effect": "write", "need": {"verbs": ["observe"]},
        "timeout_ms": 30_000,
    }]);
    let mut door = Door::open(&host.here.socket());
    door.send_line(&json!({"type": "creator_register", "declaration": declared}).to_string());
    let ready = door.until_type("creator_ready");
    let announce = json!({
        "type": "block_announce", "generation": ready["generation"],
        "announce": {
            "external": "one", "flavor": "room", "name": "one", "session": "work",
            "reach": "granted",
        },
    });
    door.send_line(&announce.to_string());
    let block: BlockKey = block_id(&door.until_type("block_announced")).parse()?;
    door.send_line(&list_done(&ready));
    let mut looks = host.device(
        "looks",
        &[&format!("inventory,observe@session:{}", host.session)],
    );
    let refused = call(&mut looks, block, "wipe", &json!({}));
    assert!(refused.is_err());
    assert!(door.is_quiet());
    Ok(())
}
