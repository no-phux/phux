use super::{Turns, is_whole, programs};
use serde_json::Value;

/// The released 1.x, and the one that is judged.
const OLD: usize = 0;
const NEW: usize = 1;

/// What is there for somebody who asks `program`.
struct There {
    letters: Value,
    claims: Value,
}

impl Turns {
    /// Whether it was there already, and the id of the letter.
    fn writes(&self, program: usize, operation: &str) -> (bool, String) {
        let sent = self.says_letter(program, "ana", "ben", operation).unwrap();
        let id = sent["mail"]["id"].as_str().unwrap().to_owned();
        (sent["replayed"] == true, id)
    }

    fn there(&self, program: usize) -> There {
        let read = ["mail", "read", "--all", "--peek"];
        There {
            letters: self.well(program, "ben", &read)["mail"].take(),
            claims: self.well(program, "ana", &["claim", "list"])["claims"].take(),
        }
    }

    /// Both say the same of the store, which has so much in it.
    fn agree(&self, letters: usize, claims: usize) {
        let (old, new) = (self.there(OLD), self.there(NEW));
        assert_eq!(old.letters, new.letters);
        assert_eq!(old.claims, new.claims);
        assert_eq!(old.letters.as_array().unwrap().len(), letters);
        assert_eq!(old.claims.as_array().unwrap().len(), claims);
    }
}

/// Each has a keeper of its own, so each step of another program hands the store over.
#[test]
fn a_store_of_phux_1x_goes_on_and_1x_still_reads_it() {
    programs::differ();
    let [_, judged] = programs::both();
    let turns = Turns::of([phux_old_server::program().unwrap(), judged]);
    let operations = ["1", "2", "3", "4"].map(|digit| digit.repeat(32));
    let [first, second, third, fourth] = &operations;

    let task = turns.well(OLD, "ana", &["mission", "add", "a task", "--repo", "r"]);
    let (_, id) = turns.writes(OLD, first);
    turns.well(OLD, "ben", &["mail", "ack", &id]);
    let (_, unread) = turns.writes(OLD, second);
    assert_eq!(turns.takes_path(OLD, "/old"), 1);
    assert_eq!(turns.takes_path(OLD, "/gone"), 2);
    turns.well(OLD, "ana", &["claim", "release", "2"]);

    turns.agree(2, 1);
    assert_eq!(turns.writes(NEW, first), (true, id));
    let waited = turns.well(NEW, "ben", &["mail", "wait", "--timeout", "0"]);
    assert_eq!(waited["mail"][0]["id"], *unread, "{waited}");
    assert_eq!(waited["mail"].as_array().unwrap().len(), 1, "{waited}");
    let (_, newer) = turns.writes(NEW, third);
    assert_eq!(turns.takes_path(NEW, "/new"), 3);
    turns.well(NEW, "ana", &["claim", "renew", "1"]);

    turns.agree(3, 2);
    assert_eq!(turns.writes(OLD, third), (true, newer));
    assert!(!turns.writes(OLD, fourth).0);
    turns.well(OLD, "ana", &["claim", "release", "3"]);
    assert_eq!(turns.takes_path(OLD, "/last"), 4);
    let tasks = turns.well(OLD, "ana", &["mission", "list"]).to_string();
    assert!(tasks.contains("a task"), "{task} is not in {tasks}");

    turns.agree(4, 2);
    turns.ends_all();
    assert!(is_whole(&turns.at.store), "the file is damaged");
}
