//! What a person has set wrong keeps a server from starting, or does not. It is
//! the same for each server that there is.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::process::Stdio;

use crate::line::Computer;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PAIRED: &str = "[policy]\nmode = \"paired\"\n";
const QUIC: [&str; 2] = ["--quic", "127.0.0.1:0"];

/// What is wrong, and a word of why it does not start. Without one it starts.
#[derive(Debug)]
struct Case {
    config: &'static str,
    /// A file of its state, which then says nothing that can be read.
    junk: Option<&'static str>,
    args: &'static [&'static str],
    env: Option<(&'static str, &'static str)>,
    why: Option<&'static str>,
}

const FINE: Case = Case {
    config: "",
    junk: None,
    args: &[],
    env: None,
    why: None,
};

#[test]
fn a_server_starts_or_says_why_not() -> Tested {
    for case in [
        FINE,
        Case {
            config: PAIRED,
            args: &QUIC,
            ..FINE
        },
        Case {
            config: "x = [",
            why: Some("config.toml"),
            ..FINE
        },
        Case {
            args: &QUIC,
            why: Some("[policy] mode"),
            ..FINE
        },
        Case {
            config: PAIRED,
            junk: Some("workload-ca.pem"),
            why: Some("workload authority"),
            ..FINE
        },
        Case {
            config: PAIRED,
            junk: Some("workload-keys"),
            why: Some("workload authority"),
            ..FINE
        },
        // Who may come in is only asked where somebody may.
        Case {
            junk: Some("workload-keys"),
            ..FINE
        },
        // One address that is none closes one door.
        Case {
            env: Some(("PHUX_QUIC_ADDR", "nonsense")),
            ..FINE
        },
    ] {
        tried(&case)?;
    }
    Ok(())
}

fn tried(case: &Case) -> Tested {
    let here = Computer::new()?;
    let home = here.home.path();
    let config = home.join(".config/phux");
    fs::create_dir_all(&config)?;
    fs::write(config.join("config.toml"), case.config)?;
    if let Some(name) = case.junk {
        let state = home.join("state/phux-dev");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&state)?;
        fs::write(state.join(name), "junk\n")?;
        fs::set_permissions(state.join(name), fs::Permissions::from_mode(0o600))?;
    }
    let mut server = here.command(&[&["server"], case.args].concat());
    if let Some((name, value)) = case.env {
        server.env(name, value);
    }
    let mut server = server.stderr(Stdio::piped()).spawn()?;
    let Some(why) = case.why else {
        until("the server", || {
            assert!(matches!(server.try_wait(), Ok(None)), "{case:?}");
            (here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
        });
        here.stops()?;
        server.wait()?;
        return Ok(());
    };
    let ended = until("its end", || server.try_wait().ok()?);
    let mut said = String::new();
    let from = server.stderr.as_mut().ok_or("no words")?;
    from.read_to_string(&mut said)?;
    assert!(!ended.success(), "{case:?}");
    assert!(said.contains(why), "{case:?}: {said}");
    assert!(!here.socket().exists(), "{case:?}");
    Ok(())
}
