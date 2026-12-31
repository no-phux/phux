//! What the server finds out about a program by itself: from its name, its
//! title, its report, and how it reads.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use phux_client_core::blocks::{OpenTab, Request};
use serde_json::Value;

use crate::cli::{phux, with};
use crate::client::Client;
use crate::life::{command, made, session};
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

fn program(home: &Path, name: &str, script: &str) -> std::io::Result<PathBuf> {
    let path = home.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\n{script}\nwhile read -r line; do :; done\n"),
    )?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

/// What is said of the agent in a block, once it waits for somebody.
fn blocked(server: &Server, at: &str) -> Value {
    until("it is blocked", || {
        let shown = phux(server, &["agent", "show", "--json", at]).json();
        let agent = &shown["agents"][0];
        (agent["state"] == "blocked").then(|| agent.clone())
    })
}

/// A harness that no code names, only a manifest in the person's config.
#[test]
fn an_agent_is_known_by_what_a_manifest_says() -> Tested {
    const MANIFEST: &str = r#"
kind = "fakeharness"
binaries = ["fakeharness"]
[identity]
family = "fake_harness"
label = "Fake Harness"
[[rules]]
id = "fake-asks"
state = "blocked"
region = "viewport"
match = { contains = "fake harness asks" }
"#;
    let home = tempfile::tempdir()?;
    configure(home.path(), "")?;
    let rules = home.path().join(".config/phux/agent-rules");
    fs::create_dir_all(&rules)?;
    fs::write(rules.join("fakeharness.toml"), MANIFEST)?;
    let says = "echo 'the fake harness asks: proceed?'";
    let fake = program(home.path(), "fakeharness", says)?;
    let server = Server::at(home);
    let fake = fake.to_str().ok_or("no path")?;
    let agent = blocked(&server, &with(&server, "work", &[fake]));
    assert_eq!(agent["agent"]["id"], "fakeharness", "{agent}");
    Ok(())
}

/// Its title may be all that says so.
#[test]
fn an_agent_is_known_by_its_title() -> Tested {
    let server = Server::new();
    let omp = program(server.home.path(), "omp", r"printf '\033]2;π ! e2e\007'")?;
    let at = with(&server, "work", &[omp.to_str().ok_or("no path")?]);
    let agent = blocked(&server, &at);
    assert_eq!(agent["agent"]["id"], "omp", "{agent}");
    assert_eq!(agent["title"], "π ! e2e", "{agent}");
    Ok(())
}

/// Any program can say what it does, and is called what it says.
#[test]
fn a_program_reports_itself() -> Tested {
    let server = Server::new();
    let says = |name: &str, more: &str| {
        let report =
            format!(r"printf '\033]7501;state=blocked:kind=permission:app=mytool{more}\033\\'");
        program(server.home.path(), name, &report)
    };
    let titled = says("titled", ":title=ZGVwbG95")?;
    let at = with(&server, "one", &[titled.to_str().ok_or("no path")?]);
    let agent = blocked(&server, &at);
    assert_eq!(agent["agent"]["id"], "mytool", "{agent}");
    let listed = phux(&server, &["ls", "--json", "one"]).json();
    assert_eq!(listed["blocks"][0]["note"], "deploy", "{listed}");
    let untitled = says("untitled", "")?;
    let at = with(&server, "two", &[untitled.to_str().ok_or("no path")?]);
    let agent = blocked(&server, &at);
    assert_eq!(agent["agent"]["id"], "mytool", "{agent}");
    Ok(())
}

/// The next server hears again what every agent does, and only one of them does
/// something else.
#[test]
fn a_hook_hears_nothing_of_an_upgrade_but_what_changed() -> Tested {
    let home = tempfile::tempdir()?;
    let heard = home.path().join("heard");
    let hook = format!(
        r#"[[hooks.agent-state-changed]]
action = {{ kind = "run", command = "echo $PHUX_TERMINAL_ID $PHUX_FROM-$PHUX_TO >> {}" }}
"#,
        heard.display()
    );
    configure(home.path(), &hook)?;
    let blocked = r"printf '\033]7501;state=blocked:app=claude-code\033\\'";
    let itself = program(home.path(), "itself", blocked)?;
    let goes_on = r#"until [ -e "$HOME/go" ]; do sleep 0.01; done"#;
    let works = r"printf '\033]7501;state=working:app=claude-code\033\\'";
    let other = program(
        home.path(),
        "other",
        &format!("{blocked}\n{goes_on}\n{works}"),
    )?;
    let server = Server::at(home);
    let are = |all: &[String]| {
        until(&format!("{all:?}"), || {
            let told = fs::read_to_string(&heard).unwrap_or_default();
            let mut told: Vec<_> = told.lines().map(str::to_owned).collect();
            told.sort();
            (told == all).then_some(())
        });
    };
    let mut all = Vec::new();
    let mut runs = |name: &str, program: &[&str]| {
        let at = with(&server, name, program);
        all.push(format!("{} -blocked", at.trim_start_matches('@')));
        at
    };
    for name in ["one", "two"] {
        let at = runs(name, &["cat"]);
        phux(&server, &["ask", &at, "Go on?"]).ok();
    }
    runs("three", &[itself.to_str().ok_or("no path")?]);
    let changes = runs("four", &[other.to_str().ok_or("no path")?]);
    all.sort();
    are(&all);

    fs::remove_file(&heard)?;
    fs::write(server.home.path().join("go"), "")?;
    for _ in 0..2 {
        let said = phux(&server, &["upgrade", "--json"]);
        assert_eq!(said.code, Some(0), "{said:?}");
    }
    let changes = changes.trim_start_matches('@');
    let mut news = vec![format!("{changes} blocked-working")];
    // Each is told of after all that was to be told before.
    for name in ["late", "later"] {
        let at = with(&server, name, &[itself.to_str().ok_or("no path")?]);
        news.push(format!("{} -blocked", at.trim_start_matches('@')));
        news.sort();
        are(&news);
    }
    Ok(())
}

/// One that reads keys does not echo either, and hides nothing.
#[test]
fn a_password_is_told_from_other_reading() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let script = "stty -echo; printf 'Password: '; read secret; \
                  stty -icanon min 1; printf 'raw: '; exec cat >/dev/null";
    let tab = Request::open_tab(
        session,
        None,
        &OpenTab::of(command(&["/bin/sh", "-c", script])),
    );
    let block = made(&client.done(&tab));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "Password: ");
    let reads = |client: &Client| client.occupants.get(&block).map(|one| one.password);
    client.until("a password", |client| reads(client) == Some(true));
    client.type_in(view, "hunter2\n");
    client.shows(view, "raw: ");
    client.until("none any more", |client| reads(client) == Some(false));
    let shown = String::from_utf8_lossy(&client.output).into_owned();
    assert!(!shown.contains("hunter2"), "{shown}");
}

/// The hook of `docs/hooks.md`, for an agent that only its own report names.
#[test]
fn a_hook_hears_the_kind_of_a_program_that_reports_itself() -> Tested {
    let home = tempfile::tempdir()?;
    let heard = home.path().join("heard");
    let hook = format!(
        r#"[[hooks.agent-state-changed]]
when = {{ agent-kind-startswith = "claude", to = "blocked" }}
action = {{ kind = "run", command = "echo $PHUX_AGENT_KIND $PHUX_AGENT_NAME >> {}" }}
"#,
        heard.display()
    );
    configure(home.path(), &hook)?;
    let report = r"printf '\033]7501;state=blocked:app=claude-code\033\\'";
    let itself = program(home.path(), "itself", report)?;
    let server = Server::at(home);
    with(&server, "work", &[itself.to_str().ok_or("no path")?]);
    let told = until("the hook ran", || {
        fs::read_to_string(&heard)
            .ok()
            .filter(|told| told.ends_with('\n'))
    });
    assert_eq!(told, "claude claude-code\n");
    Ok(())
}
