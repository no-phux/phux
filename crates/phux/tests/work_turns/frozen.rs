use std::path::Path;

use super::{Turns, is_whole, programs};

/// Everybody who has letters in them.
const READERS: [&str; 6] = ["pi@7", "alex", "mini/pi@3", "omp@8", "@8", "ci"];

/// Both programs make the same of a store that an older phux left: what they say,
/// and what is in the file after it.
#[test]
fn frozen_stores_are_the_same_to_both_programs() {
    programs::differ();
    for name in ["work-store-mail", "work-store-tasks"] {
        let [rust, judged] = programs::both().map(|program| {
            let alone = Turns::of([program.clone(), program]);
            let said = reads(&alone, name);
            (alone, said)
        });
        assert_eq!(rust.1, judged.1, "{name}");
        for (turns, _) in [rust, judged] {
            goes_on(&turns, name);
        }
    }
}

/// What it says, and the whole file once it has gone.
fn reads(turns: &Turns, name: &str) -> (Vec<String>, String) {
    let store = &turns.at.store;
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let fixture = format!("../phux-work/tests/fixtures/frozen/{name}/0001.sql");
    let sql = std::fs::read_to_string(super::runner::manifest_dir().join(fixture)).unwrap();
    let file = rusqlite::Connection::open(store).unwrap();
    file.pragma_update(None, "foreign_keys", "OFF").unwrap();
    file.execute_batch(&sql).unwrap();
    drop(file);
    let mut said = vec![turns.well(0, "ci", &["claim", "list"]).to_string()];
    for reader in READERS {
        let read = ["mail", "read", "--all", "--peek"];
        said.push(turns.well(0, reader, &read).to_string());
    }
    turns.ends_all();
    (said, held(store))
}

fn held(store: &Path) -> String {
    phux_frozen::sqlite::dump(store).unwrap()
}

/// Letters that were shown or are on their way are not handed out, and a fence
/// is higher than all before it.
fn goes_on(turns: &Turns, name: &str) {
    let has_mail = name == "work-store-mail";
    let waited = turns.well(0, "omp@8", &["mail", "wait", "--timeout", "0"]);
    let bodies = waited["mail"].as_array().unwrap().iter();
    let bodies: Vec<_> = bodies.map(|letter| letter["body"].as_str()).collect();
    let free = if has_mail {
        vec![Some("Waiting.")]
    } else {
        vec![]
    };
    assert_eq!(bodies, free);
    let fence = turns.takes_path(0, "/home/u/released");
    assert_eq!(fence, if has_mail { 5 } else { 1 });
    turns.ends_all();
    assert!(is_whole(&turns.at.store), "the file is damaged");
}
