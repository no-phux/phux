//! What every command says about a pane of another computer.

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

#[test]
fn every_document_names_the_computer_of_a_pane_there() {
    walk(true);
}

#[test]
fn every_verb_names_the_computer_of_a_pane_there() {
    walk(false);
}

fn walk(in_json: bool) {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    far.does(&["mission", "new", "Ship it", "-s", "work"]);
    far.does(&["mission", "add", "a"]);
    let lines = include_str!("../../src/tests/far_verbs.txt").lines();
    let mut wrong = Vec::new();
    for line in lines.filter(|line| !line.starts_with('#')) {
        // The numbers that a hint gives as an example are small.
        let mut panes = Vec::new();
        let args: Vec<String> = line
            .split(' ')
            .filter(|word| in_json || *word != "--json")
            .map(|word| {
                let pane = match word {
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
        for pane in panes {
            far.says(&["kill", "--yes", &format!("@{pane}")]);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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
        let tries = || near.ran_there().lines().count();
        let had = tries();
        until("some tries to reach it", || {
            (tries() > had + 4).then_some(())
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
