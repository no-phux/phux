//! Every line of somebody's settings is decided, and the agent is told: the
//! whole prompt and its document, for the five programs that are read. With
//! `PHUX_UPDATE_MIGRATE_GOLDENS` set, `phux` in Rust writes them anew.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{Computer, Tested, installs};
use crate::server::{SOON, until};

/// What the agent is told of tmux, and of all else.
const TMUX: &str = include_str!("tmux.txt");
const REST: &str = include_str!("rest.txt");
/// Where the second one begins.
const SPLIT: &str = "## zellij\n";
/// What follows this is the list of all actions.
const ACTIONS: &str = "## Actions you may bind\n";

/// An agent that writes down what it was told.
const TELLS: &str =
    "printf '%s\\n' \"$@\" end > ~/codex.part && mv ~/codex.part ~/codex.told\nexec cat";

/// The files of a home, each after a line with its name.
fn somebody() -> Result<Computer, Box<dyn std::error::Error>> {
    let here = Computer::new()?;
    for file in include_str!("home.txt").split("=== ").skip(1) {
        let (name, text) = file.split_once('\n').ok_or("no text")?;
        let path = here.home.path().join(name);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path, text)?;
    }
    Ok(here)
}

/// The document and its prompt, without what is another one at each run.
fn says(here: &Computer, args: &[&str]) -> Result<(Value, String), Box<dyn std::error::Error>> {
    let said = here.phux(&[&["migrate", "--print", "--json"], args].concat())?;
    assert_eq!(said.code, Some(0), "{said:?}");
    let mut doc = said.json();
    let text = doc["prompt"].take();
    let text = text.as_str().ok_or("no prompt")?;
    assert_eq!(doc["prompt_bytes"], json!(text.len()));
    doc["prompt_bytes"] = json!(null);
    // Whoever runs this may have one where every home finds it.
    if !args.contains(&"--agent") {
        doc["agent"] = json!(null);
    }

    let home = here.home.path().to_str().ok_or("no text")?;
    let doc = serde_json::from_str(&doc.to_string().replace(home, "@HOME@"))?;
    let runs = text.split(" config check ").next().unwrap_or_default();
    let phux = runs.rsplit('`').next().unwrap_or_default();
    let mut text = text.replace(phux, "@PHUX@").replace(home, "@HOME@");
    if let Some(at) = text.find("config.toml.bak-") {
        let date = at + "config.toml.bak-".len();
        text.replace_range(date..date + "2027-01-01".len(), "@DATE@");
    }
    Ok((doc, text))
}

fn is(name: &str, text: &str) -> Tested {
    let at = std::env::var("CARGO_MANIFEST_DIR")?;
    let at = Path::new(&at).join("tests/server/migrate");
    let at = at.join(name);
    if std::env::var_os("PHUX_UPDATE_MIGRATE_GOLDENS").is_some() {
        fs::write(at, text)?;
        return Ok(());
    }
    assert_eq!(text, fs::read_to_string(at)?, "{name}");
    Ok(())
}

#[test]
fn the_whole_prompt_for_the_five_programs() -> Tested {
    let here = somebody()?;
    let (doc, text) = says(&here, &[])?;
    let (text, actions) = text.split_once(ACTIONS).ok_or("no actions")?;
    let (tmux, _) = text.split_once(SPLIT).ok_or("no zellij")?;
    is("tmux.txt", tmux)?;
    is("rest.txt", &text[tmux.len()..])?;
    is("five.json", &format!("{doc:#}\n"))?;

    let mut rust = somebody()?;
    rust.program = crate::runner::rust_phux();
    let (_, theirs) = says(&rust, &[])?;
    let (_, theirs) = theirs.split_once(ACTIONS).ok_or("no actions")?;
    assert_eq!(actions, theirs);
    Ok(())
}

/// What the prompt above does not have.
fn is_new(text: &str) -> String {
    let fixed: BTreeSet<_> = TMUX.lines().chain(REST.lines()).collect();
    let text = text.split(ACTIONS).next().unwrap_or_default();
    let own = text.lines().filter(|line| !fixed.contains(line));
    own.flat_map(|line| [line, "\n"]).collect()
}

#[test]
fn each_choice_changes_what_is_told() -> Tested {
    let here = somebody()?;
    let mut all = String::new();
    let mut add = |args: &[&str]| -> Tested {
        let (doc, text) = says(&here, args)?;
        let doc = format!(
            "{} {} {} {}",
            doc["prefix"], doc["mode"], doc["theme"], doc["agent"]
        );
        writeln!(all, "==== {}\n{doc}", args.join(" "))?;
        all += &is_new(&text);
        Ok(())
    };
    add(&["--advanced", "--source", "tmux"])?;
    add(&["--prefix", "C-b", "--source", "tmux"])?;
    add(&["--source", "herdr", "--source", "rex"])?;
    let config = here.home.path().join(".config/phux/config.toml");
    fs::write(&config, "[theme]\nname = \"tokyo-night\"\n")?;
    add(&["--source", "ghostty", "--source", "zellij"])?;
    fs::remove_file(&config)?;
    add(&["--source", "herdr", "--agent", "codex"])?;
    is("choices.txt", &all)
}

#[test]
fn what_can_not_be_done_is_said() -> Tested {
    let here = Computer::new()?;
    let nothing = here.phux(&["migrate"])?;
    assert_eq!(nothing.code, Some(0), "{nothing:?}");
    assert_eq!(
        nothing.out,
        "Nothing to migrate: no tmux, zellij, Ghostty, herdr or Rex config found.\n"
    );
    let doc = here.phux(&["migrate", "--json"])?.json();
    assert_eq!(doc["sources"], json!([]));
    assert!(doc.get("prompt").is_none(), "{doc}");

    let here = somebody()?;
    let refused = |args: &[&str], code: &str, message: &str| -> Tested {
        let said = here.phux(&[&["migrate", "--json"], args].concat())?;
        assert_eq!(said.code, Some(2), "{said:?}");
        let error = &serde_json::from_str::<Value>(&said.err)?["error"];
        assert_eq!(error["code"], code, "{said:?}");
        let told = error["message"].as_str().unwrap_or_default();
        assert!(told.contains(message), "{told}");
        Ok(())
    };
    refused(&["--prefix", "ctrl+b"], "usage_error", "--prefix ctrl+b: ")?;
    let everywhere = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    let has = |name| {
        everywhere
            .iter()
            .any(|dir| Path::new(dir).join(name).exists())
    };
    if !["claude", "codex", "opencode"].into_iter().any(has) {
        refused(&[], "usage_error", "no coding agent found")?;
        refused(
            &["--agent", "codex"],
            "usage_error",
            "codex is not installed",
        )?;
    }
    installs(&here, "claude", "exec cat")?;
    installs(&here, "codex", TELLS)?;
    refused(
        &[],
        "usage_error",
        "several agents are installed: claude, codex",
    )
}

/// Asked at a terminal, the person's answers are the same as the words.
#[test]
fn what_is_left_open_is_asked_at_a_terminal() -> Tested {
    let here = somebody()?;
    installs(&here, "claude", "exec cat")?;
    installs(&here, "codex", TELLS)?;
    let mut asks = here.at_a_terminal("migrate", &[]);
    for (question, answer) in [
        ("How closely should phux follow your tmux setup?", "\r"),
        ("tmux's prefix is C-Space; phux's is C-a.", "2\r"),
        ("Which agent should migrate your config?", "codex\r"),
    ] {
        asks.await_painted(&[question], SOON);
        asks.send(answer.as_bytes());
    }
    let told = until("the agent begins", || {
        let told = fs::read_to_string(here.home.path().join("codex.told")).ok()?;
        told.ends_with("end\n").then_some(told)
    });
    assert!(told.starts_with("--\nMove my terminal setup into phux"));
    assert!(told.contains("prefix = \"C-Space\""), "{told}");
    drop(asks);
    here.stops()
}
