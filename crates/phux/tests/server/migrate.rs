//! `phux migrate`: an agent reads the settings of another multiplexer. It needs
//! a server only to open that agent.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;

use serde_json::Value;

use crate::line::Computer;
use crate::server::{built, until};

mod prompts;

type Tested = Result<(), Box<dyn Error>>;

/// Somebody who has tmux settings, and claude.
fn with_an_agent() -> Result<Computer, Box<dyn Error>> {
    let here = Computer::new()?;
    std::fs::write(here.home.path().join(".tmux.conf"), "set -g mouse on\n")?;
    installs(&here, "claude", "pwd > ~/began\nexec cat")?;
    Ok(here)
}

/// An agent that does this.
fn installs(here: &Computer, name: &str, does: &str) -> Tested {
    let bin = here.home.path().join(".local/bin");
    std::fs::create_dir_all(&bin)?;
    let agent = bin.join(name);
    std::fs::write(&agent, format!("#!/bin/sh\n{does}\n"))?;
    std::fs::set_permissions(&agent, PermissionsExt::from_mode(0o755))?;
    Ok(())
}

const MIGRATE: [&str; 4] = ["migrate", "--json", "--agent", "claude"];

#[test]
fn what_is_only_printed_asks_no_server() -> Tested {
    let here = with_an_agent()?;
    let said = here.phux(&["migrate", "--print", "--json"])?;
    assert_eq!(said.code, Some(0), "{said:?}");
    assert!(
        said.json()["prompt"]
            .as_str()
            .is_some_and(|text| text.contains("mouse"))
    );
    assert!(!here.socket().exists());
    Ok(())
}

#[test]
fn the_agent_gets_a_session_and_the_server_is_started_for_it() -> Tested {
    let here = with_an_agent()?;
    let path = here.home.path().join(".local/bin");
    let path = format!("{}:/usr/bin:/bin", path.display());
    for name in ["migrate", "migrate-2"] {
        let done = here.command(&MIGRATE).env("PATH", &path).output()?;
        assert!(done.status.success(), "{done:?}");
        let made: Value = serde_json::from_slice(&done.stdout)?;
        assert_eq!(made["launched"]["session"], name, "{made}");
    }
    let began = until("the agent runs", || {
        std::fs::read_to_string(here.home.path().join("began"))
            .ok()
            .filter(|at| at.ends_with('\n'))
    });
    assert!(began.contains("phux"), "beside the settings: {began}");
    here.stops()
}

#[test]
fn in_a_pane_the_agent_opens_beside_it() -> Tested {
    let here = with_an_agent()?;
    here.starts(&["--no-seed"])?;
    let (phux, home) = (built("phux"), here.home.path());
    let (bin, out) = (home.join(".local/bin"), home.join("out"));
    let types = format!(
        "PATH={}:$PATH {} {} > {out}.part && mv {out}.part {out}; exec cat",
        bin.display(),
        std::path::Path::new(&phux).display(),
        MIGRATE.join(" "),
        out = out.display(),
    );
    here.does(&["new", "--json", "-s", "work", "--", "/bin/sh", "-c", &types])?;
    let made = until("the agent is opened", || std::fs::read_to_string(&out).ok());
    let made: Value = serde_json::from_str(&made)?;
    assert_eq!(made["launched"]["pane"], "@2", "{made}");
    assert_eq!(here.blocks()?.len(), 2);
    here.stops()
}
