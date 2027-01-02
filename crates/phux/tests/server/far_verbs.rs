//! What every command says about a pane of another computer.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::box_there::Any;
use crate::cli::{Said, starts};
use crate::server::until;

/// The pane `number` there, where `said` has only the number: that is another
/// pane here, or none.
fn bare(number: u64, said: &str) -> bool {
    let at = format!("@{number}");
    said.match_indices(&at).any(|(start, _)| {
        let before = said[..start].chars().next_back();
        let after = said[start + at.len()..].chars().next();
        before != Some('/') && !after.is_some_and(|next| next.is_ascii_digit())
    })
}

/// The same in a document. What a person reads may name the computer after it.
fn bare_in(number: u64, said: &Value) -> bool {
    match said {
        Value::String(text) => bare(number, text) && !text.contains("on 'box'"),
        Value::Array(all) => all.iter().any(|one| bare_in(number, one)),
        Value::Object(all) => all.iter().any(|(key, one)| {
            // A number alone is right only beside what says where it is.
            let at = key
                .strip_suffix("terminal_id")
                .map(|name| format!("{name}at"));
            let at = at.or_else(|| (key == "pane").then(|| "at".to_owned()));
            let is_id = at.is_some_and(|at| !all.contains_key(&at)) || key == "terminal_ids";
            let numbers = one
                .as_array()
                .map_or_else(|| vec![one], |all| all.iter().collect());
            is_id && numbers.contains(&&Value::from(number)) || bare_in(number, one)
        }),
        _ => false,
    }
}

fn made(far: &Any, args: &[&str]) -> u64 {
    let args = [&["spawn", "--json", "--session", "work"], args].concat();
    let made: Value = serde_json::from_str(&far.does(&args)).unwrap();
    made["terminal_id"].as_u64().unwrap()
}

/// Which panes a line of the list gets.
#[derive(Clone, Copy, PartialEq)]
enum Panes {
    There,
    /// The other computer has none with that number.
    Gone,
    /// As `Gone`, but the first of two is one of this computer.
    FirstHere,
    SecondHere,
}

#[test]
fn every_document_names_the_computer_of_a_pane_there() {
    walk(true, Panes::There);
}

#[test]
fn every_verb_names_the_computer_of_a_pane_there() {
    walk(false, Panes::There);
}

#[test]
fn every_verb_names_the_computer_of_a_pane_that_is_not_there() {
    for in_json in [true, false] {
        walk(in_json, Panes::Gone);
    }
}

/// Such a verb may ask both computers.
#[test]
fn every_verb_with_a_pane_here_names_the_computer_of_the_other() {
    for panes in [Panes::FirstHere, Panes::SecondHere] {
        for in_json in [true, false] {
            walk(in_json, panes);
        }
    }
}

fn walk(in_json: bool, which: Panes) {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    // Phux in Blood has none.
    let has_missions = std::env::var_os("PHUX_TEST_NO_RUST").is_none();
    if has_missions {
        far.does(&["mission", "new", "Ship it", "-s", "work"]);
        far.does(&["mission", "add", "a"]);
    }
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    let here = match which {
        Panes::There | Panes::Gone => None,
        Panes::FirstHere => Some("A"),
        Panes::SecondHere => Some("B"),
    };
    let lines = include_str!("../../src/tests/far_verbs.txt").lines();
    let lines = lines.filter(|line| !line.starts_with('#'));
    let lines = lines.filter(|line| has_missions || !line.starts_with("mission "));
    let mut wrong = Vec::new();
    for line in lines.filter(|line| here.is_none() || line.split(' ').any(|word| word == "B")) {
        // The numbers that a hint gives as an example are small.
        let mut panes = Vec::new();
        let args: Vec<String> = line
            .split(' ')
            .filter(|word| in_json || *word != "--json")
            .map(|word| {
                if here == Some(word) {
                    return "@1".to_owned();
                }
                let pane = match word {
                    "A" | "E" if which != Panes::There => 4076,
                    "B" if which != Panes::There => 4077,
                    "A" | "B" => made(&far, &["--", "/bin/cat"]),
                    "E" => made(&far, &["--retain", "--", "/usr/bin/true"]),
                    _ => return word.to_owned(),
                };
                panes.push(pane);
                format!("box/@{pane}")
            })
            .collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let said = near.says(&args);
        for text in [&said.out, &said.err] {
            let documents = serde_json::Deserializer::from_str(text).into_iter::<Value>();
            let documents: Result<Vec<_>, _> = documents.collect();
            // Else it is not JSON, and a person reads it line by line.
            let documents = documents.unwrap_or_else(|_| text.lines().map(Value::from).collect());
            let is_bare = |pane: &u64| documents.iter().any(|one| bare_in(*pane, one));
            if panes.iter().any(is_bare) {
                wrong.push(format!("{line}: {text}"));
            }
        }
        // A computer has only so many terminals.
        for pane in panes.into_iter().filter(|_| which == Panes::There) {
            far.says(&["kill", "--yes", &format!("@{pane}")]);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_ports_of_a_pane_there_are_looked_for_on_that_pane() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let said = near.says(&["forward", "box/@1"]);
    assert!(said.err.contains("box/@1 listens on no"), "{said:?}");
}

/// It says that the computer is away in one line, and not in one for each try to reach it.
#[test]
fn a_wait_for_a_computer_that_is_away_is_not_told_again_and_again() -> std::io::Result<()> {
    let (near, mut far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    let started = far.home().join("started");
    let command = format!("touch '{}'; sleep 60", started.display());
    let mut run = near.command(&["run", "--timeout", "50", "box/@1", &command]);
    let mut run = starts(&mut run)?;
    until("the command runs", || started.exists().then_some(()));
    if let Any::Two(server) = &mut far {
        assert!(server.end().success());
        // Long enough for some tries to reach it.
        let away = Instant::now();
        until("some tries", || {
            (away.elapsed() > Duration::from_secs(3)).then_some(())
        });
        server.again();
    }
    until("it ends", || run.try_wait().ok()?);
    let said = Said::of(run.wait_with_output()?);
    assert!(said.err.contains("its exit code is not known"), "{said:?}");
    let lines = said.err.matches("lost the server connection").count();
    assert!(lines <= 1, "{said:?}");
    Ok(())
}
