//! What others may do with a program's block does not reach past it, whatever
//! they have that program say.

use std::error::Error;

use serde_json::{Value, json};

use super::{block_id, declaration, list_done};
use crate::cli::{phux, with};
use crate::door::Door;
use crate::guests::Host;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

/// A program with two blocks in one session, the first of them shared.
struct Rooms {
    door: Door,
    shared: Value,
    private: String,
}

fn declared() -> Value {
    let mut declared = declaration("acme.rooms");
    declared["flavors"][0]["facts"]["can_be_bound_to"] = json!(true);
    declared
}

impl Rooms {
    fn new(here: &Computer, session: &str) -> Self {
        let mut door = Door::open(&here.socket());
        let register = json!({"type": "creator_register", "declaration": declared()});
        door.send_line(&register.to_string());
        let ready = door.until_type("creator_ready");
        let [shared, private] = [("shared", "granted"), ("private", "owner_only")].map(|room| {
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
        }
    }

    /// Why the shared one is not tied to the private one.
    fn ties(&mut self) -> String {
        let mut rebind = self.shared.clone();
        rebind["bound_to"] = json!(self.private);
        self.door.send_line(&rebind.to_string());
        self.door.until_type("refused")["why"].to_string()
    }
}

fn sees(who: &Computer, computer: &str) -> Result<(), Box<dyn Error>> {
    let listed = who.phux(&["ls", "--json", "--remote", computer])?;
    let is_right = listed.out.contains("shared") && !listed.out.contains("private");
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
