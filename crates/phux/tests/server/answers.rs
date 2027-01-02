//! What `phux` answers with `--json` to those who write against it: every field, and of which type.
//! `answers.txt` is what phux 2.0.2 gives, and the names with the computer (`…at`) that came after
//! 2.1.0. Any other `phux` here gives the same.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::cli::phux;
use crate::server::{Server, until};

type Fields = BTreeMap<String, BTreeSet<&'static str>>;

fn fields_of(value: &Value, at: &str, out: &mut Fields) {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "record",
    };
    let kinds = out.entry(at.to_owned()).or_default();
    kinds.insert(kind);
    // The server finds out which program runs there, and may not know it yet.
    if at.ends_with(".program") {
        kinds.extend(["null", "text"]);
    }
    match value {
        Value::Array(all) => {
            for one in all {
                fields_of(one, &format!("{at}[]"), out);
            }
        }
        Value::Object(all) => {
            for (name, one) in all {
                fields_of(one, &format!("{at}.{name}"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn every_answer_has_the_fields_that_scripts_read() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::new();
    let mut all = String::new();
    let mut ask = |args: &[&str], name: &str| -> Result<Value, Box<dyn std::error::Error>> {
        let said = phux(&server, args);
        let doc: Value =
            serde_json::from_str(&said.out).map_err(|why| format!("{args:?}: {why}: {said:?}"))?;
        let mut fields = Fields::new();
        fields_of(&doc, "", &mut fields);
        writeln!(all, "# {name}")?;
        for (path, kinds) in fields {
            let kinds: Vec<_> = kinds.into_iter().collect();
            writeln!(all, "{path} {}", kinds.join("|"))?;
        }
        Ok(doc)
    };
    let pane = |doc: &Value| -> Result<String, Box<dyn std::error::Error>> {
        Ok(format!(
            "@{}",
            doc["terminal_id"].as_u64().ok_or("no number")?
        ))
    };
    let first = ask(&["new", "--json", "-s", "work", "--", "cat"], "new")?;
    let first = pane(&first)?;
    let spawn = ["spawn", "--json", "--target", &first, "--", "cat"];
    let second = pane(&ask(&spawn, "spawn")?)?;
    let third = pane(&ask(&spawn, "spawn again")?)?;
    ask(&["spawn", "--json", "--", "cat"], "spawn alone")?;
    // It ends when it is told to, as an answer may have no block for one that has ended already.
    let ends = ["spawn", "--json", "--target", &first, "--", "sh", "-c"];
    let fourth = ask(
        &[&ends[..], &["read x; exit 3"]].concat(),
        "spawn of a command",
    )?;
    let fourth = pane(&fourth)?;
    ask(&["ls", "--json"], "ls")?;
    ask(&["ls", "--json", "--all"], "ls --all")?;
    ask(&["ls", "--json", "work"], "ls of a session")?;
    let insert = ["insert-pane", "--json", &first, &third];
    ask(&insert, "insert-pane")?;
    ask(&["mv", "--json", &second, &third], "mv")?;
    ask(&["swap-pane", "--json", &first, &second], "swap-pane")?;
    ask(&["ask", "--json", "--suggest", "yes", &first, "Go?"], "ask")?;
    phux(&server, &["ask", "--id", "go", &second, "Go?"]).ok();
    phux(
        &server,
        &["agent", "answer", "--id", "go", "--text", "yes", &second],
    )
    .ok();
    ask(
        &["ask", "--json", "--result", "go", &second],
        "ask --result",
    )?;
    phux(&server, &["send-keys", &fourth, "Enter"]).ok();
    // Who waits before the pane is gone hears also how it ended.
    let snapshot = ["snapshot", &fourth];
    until("the pane that ended is gone", || {
        (phux(&server, &snapshot).code != Some(0)).then_some(())
    });
    ask(&["resource", "wait", "--json", &fourth], "resource wait")?;
    let late = ["resource", "wait", "--json", "--timeout", "1", &first];
    ask(&late, "resource wait that is over")?;
    ask(
        &["snapshot", "--json", "--cells", &first],
        "snapshot --cells",
    )?;

    let at = Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("tests/server/answers.txt");
    let known = fs::read_to_string(at)?;
    let (now, was): (Vec<_>, Vec<_>) = (all.lines().collect(), known.lines().collect());
    let gone: Vec<_> = was.iter().filter(|line| !now.contains(line)).collect();
    let new: Vec<_> = now.iter().filter(|line| !was.contains(line)).collect();
    assert!(
        all == known,
        "gone: {gone:#?}\nnew: {new:#?}\nall of it:\n{all}"
    );
    Ok(())
}
