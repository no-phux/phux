//! What a pane has from around it: the environment of its server, and the
//! folder that it is in.

use std::error::Error;
use std::path::Path;

use crate::line::Computer;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// An agent that started the server left its marks there, and an agent in a
/// pane would take itself for a part of it. How programs are told apart is the
/// person's to set, and has nothing to do with that.
#[test]
fn no_pane_has_the_marks_of_an_agent_that_started_the_server() -> Tested {
    let rules = "kind = \"claude\"\nbinaries = [\"claude\"]\n";
    for own_rules in [false, true] {
        let here = Computer::new()?;
        let dir = here.home.path().join("rules");
        std::fs::create_dir(&dir)?;
        let mut server = here.command(&["server", "--ensure"]);
        server.env("CLAUDECODE", "1").env("CLAUDE_CODE_X", "1");
        server.env("CLAUDE_CONFIG_DIR", "/its/own");
        if own_rules {
            std::fs::write(dir.join("claude.toml"), rules)?;
            server.env("PHUX_AGENT_RULES_DIR", &dir);
        } else {
            server.env("PHUX_AGENT_DETECT", "0");
        }
        assert!(server.status()?.success());
        let out = here.home.path().join("has");
        let does = format!("env > {0}.new; mv {0}.new {0}; read line", out.display());
        here.does(&["new", "--json", "-s", "work", "--", "/bin/sh", "-c", &does])?;
        let has = until("the pane says what it has", || {
            std::fs::read_to_string(&out).ok()
        });
        assert!(has.contains("CLAUDE_CONFIG_DIR=/its/own"), "{has}");
        for mark in ["CLAUDECODE=", "CLAUDE_CODE_X="] {
            assert!(!has.contains(mark), "{own_rules}: {has}");
        }
        here.stops()?;
    }
    Ok(())
}

/// What a shell says of itself has the name of a link in it, and what ssh
/// passes on is a folder of another computer.
#[test]
fn a_pane_is_in_the_folder_that_the_system_says() -> Tested {
    let here = Computer::new()?;
    let home = here.home.path().canonicalize()?;
    let (real, link) = (home.join("real"), home.join("link"));
    std::fs::create_dir(&real)?;
    std::os::unix::fs::symlink(&real, &link)?;
    let _server = here.starts(&["--session", "first"])?;
    let says = |folder: &str| format!("printf '\\033]7;file://{folder}\\007'");
    let does = format!(
        "cd {}; {}; echo is-there; read line; {}; echo says-so; read line",
        link.display(),
        says(&format!("here{}", link.display())),
        says("elsewhere/usr"),
    );
    let at = here.phux(&["spawn", "--session", "first", "--", "/bin/sh", "-c", &does])?;
    let at = at.out.trim();
    let shows = |text: &str| {
        until("it says so", || {
            let shown = here.phux(&["snapshot", at]).ok()?.out;
            shown.contains(text).then_some(())
        });
    };
    let is_in = |folder: &Path| {
        let listed = here.phux(&["ls", "--json", "first"])?.json();
        let blocks = listed["blocks"].as_array().ok_or("no blocks")?.clone();
        let one = blocks.iter().find(|one| one["at"] == at);
        let is = one.ok_or("no such pane")?["directory"].clone();
        Ok::<_, Box<dyn Error>>(is == folder.display().to_string())
    };
    shows("is-there");
    until("it is in the folder", || is_in(&real).ok()?.then_some(()));
    here.does(&["send-keys", at, "Enter"])?;
    shows("says-so");
    for _ in 0..10 {
        assert!(is_in(&real)?);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    here.stops()
}
