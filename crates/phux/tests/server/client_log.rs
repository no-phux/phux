//! The log of a client, for who asks for one.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::line::Computer;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const SOON: Duration = Duration::from_secs(30);

/// The client shows the session and leaves, with this in its environment.
fn attached(here: &Computer, env: &[(&str, &str)]) {
    let mut person = here.at_a_terminal_with(env, "attach", &["work"]);
    person.await_painted(&["secret"], SOON);
    person.send(b"typed-words");
    person.await_painted(&["typed-words"], SOON);
    person.send(b"\x01d");
    person.wait_exit(SOON);
}

fn own_logs(here: &Computer) -> Tested<Vec<PathBuf>> {
    let state = here.home.path().join("state/phux-dev");
    let all = std::fs::read_dir(state)?.map(|one| Ok(one?.path()));
    let all = all.collect::<std::io::Result<Vec<_>>>()?;
    let is = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("client-") && name.ends_with(".log")
    };
    Ok(all.into_iter().filter(is).collect())
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn who_asks_for_it_has_a_log_of_the_client() -> Tested {
    let here = Computer::new()?;
    here.starts(&[
        "--session",
        "work",
        "--seed-command",
        "echo secret; exec cat",
    ])?;
    attached(&here, &[("RUST_LOG", "")]);
    assert_eq!(own_logs(&here)?, Vec::<PathBuf>::new());

    // Where the person says, as JSON.
    let named = here.home.path().join("my log");
    let name = named.to_str().ok_or("no name")?;
    attached(
        &here,
        &[
            ("PHUX_LOG", name),
            ("PHUX_LOG_FORMAT", "json"),
            ("RUST_LOG", ""),
        ],
    );
    let said = std::fs::read_to_string(&named)?;
    let lines = said.lines().map(serde_json::from_str::<Value>);
    let lines = lines.collect::<Result<Vec<_>, _>>()?;
    assert!(
        lines.iter().any(|line| {
            let what = line["fields"]["message"].as_str().unwrap_or_default();
            line["level"] == "INFO" && what.contains("work")
        }),
        "{said}"
    );
    assert!(!said.contains("secret"), "{said}");
    assert!(!said.contains("typed-words"), "{said}");
    let mode = std::fs::metadata(&named)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(own_logs(&here)?, Vec::<PathBuf>::new());

    // Or where `phux logs` looks.
    attached(&here, &[("RUST_LOG", "phux=debug")]);
    // The command in Rust starts the client in Blood, and then has a log beside it.
    let logs = own_logs(&here)?;
    let texts = logs.iter().map(std::fs::read_to_string);
    let texts = texts.collect::<std::io::Result<Vec<_>>>()?;
    let tells = |text: &&String| text.contains(" INFO phux: attached to work");
    assert_eq!(texts.iter().filter(tells).count(), 1, "{texts:?}");
    let told = here.phux(&["logs", "--client"])?;
    assert!(
        told.out.contains(" INFO phux: attached to work"),
        "{told:?}"
    );
    here.stops()?;
    Ok(())
}
