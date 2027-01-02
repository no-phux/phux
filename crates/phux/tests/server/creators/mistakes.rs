//! What a creator's program says by mistake. It hears why that did not count,
//! and goes on.

use serde_json::{Value, json};

use super::{announce, block_id, declaration, list_done};
use crate::client::Client;
use crate::door::Door;
use crate::life::session;
use crate::server::Server;

#[test]
fn a_program_hears_what_was_wrong_with_its_output() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut declares = declaration("acme.rooms");
    let output = |name: &str, delivery: &str| {
        json!({"name": name, "delivery": delivery, "formats": ["text/plain"],
               "watch": {"verbs": ["observe"]}})
    };
    declares["flavors"][0]["outputs"] = json!([output("st", "stream"), output("now", "snapshot")]);
    let mut door = Door::open(&server.socket());
    let registers = json!({"type": "creator_register", "declaration": declares});
    door.send_line(&registers.to_string());
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-1", "Plan", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    let about = |more: Value| {
        let mut line = json!({
            "block": block_id(&announced),
            "run": announced["answer"]["ok"]["new"]["run"],
            "generation": ready["generation"],
        });
        let all = line.as_object_mut().unwrap();
        all.extend(more.as_object().unwrap().clone());
        line.to_string()
    };
    let puts_out =
        |name: &str, item: Value| json!({"type": "block_output", "output": name, "item": item});
    let chunk = |seq: u64| puts_out("st", json!({"chunk": {"seq": seq, "body": "YQ=="}}));
    let cut = |format: &str, after: u64| {
        let cut = json!({"format": format, "after": after, "body": "YQ=="});
        puts_out("st", json!({"cut": {"why": "restarted", "cut": cut}}))
    };
    let snapshot = |format: &str| {
        puts_out(
            "now",
            json!({"snapshot": {"format": format, "body": "YQ=="}}),
        )
    };
    let typed = json!({"type": "input_taken", "operation": "aaaaaaaaaaaasaaaaaaaaaaabe",
                       "verdict": "taken"});

    for fine in [chunk(1), cut("text/plain", 7), chunk(8)] {
        door.send_line(&about(fine));
    }
    // What is refused changes nothing: 9 is still the next one.
    for (wrong, why) in [
        (chunk(12), "st: 12 after 8"),
        (chunk(8), "st: 8 after 8"),
        (cut("image/png", 20), "st is never in image/png"),
        (snapshot("image/png"), "never in image/png"),
        (typed, "nobody asks about that input"),
    ] {
        door.send_line(&about(wrong));
        let refused = door.until_type("refused");
        assert!(refused["why"].to_string().contains(why), "{why}: {refused}");
    }
    for fine in [chunk(9), snapshot("text/plain")] {
        door.send_line(&about(fine));
    }
    door.send_line(&about(chunk(99)));
    let refused = door.until_type("refused");
    assert!(
        refused["why"].to_string().contains("st: 99 after 9"),
        "{refused}"
    );
}
