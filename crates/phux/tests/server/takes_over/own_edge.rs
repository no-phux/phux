//! Who comes in from outside after an upgrade that went back.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{Tested, install};
use crate::devices::dials;
use crate::guests::Host;
use crate::line::Computer;
use crate::server::until_within;

/// The same program as if it were of the next version, in the place of another.
fn puts_next_version(from: &Path, to: &Path) -> std::io::Result<()> {
    let own = env!("CARGO_PKG_VERSION").as_bytes();
    let next = [&own[..own.len() - 1], b"9"].concat();
    let mut bytes = std::fs::read(from)?;
    let mut at = 0;
    while let Some(found) = bytes[at..].windows(own.len()).position(|part| part == own) {
        at += found;
        bytes[at..at + next.len()].copy_from_slice(&next);
    }
    assert!(at > 0, "{} says no version", from.display());
    let partial = to.with_extension("other");
    std::fs::write(&partial, bytes)?;
    std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))?;
    install_over(&partial, to)
}

/// A program of an update, in the place of one that runs.
fn install_over(from: &Path, to: &Path) -> std::io::Result<()> {
    let partial = to.with_extension("next");
    std::fs::copy(from, &partial)?;
    std::fs::rename(partial, to)
}

/// The server that goes on again needs the edge of its own build, and the one of
/// the next lies in its place by then. So does one whose edge ends later on.
#[test]
fn who_goes_back_has_its_own_edge() -> Tested {
    let Some(new) = std::env::var_os("PHUX_TEST_SERVER").map(PathBuf::from) else {
        return Ok(());
    };
    let mut here = Computer::new()?;
    here.program = install(here.home.path())?;
    let beside = here.program.with_file_name("phux-test-server");
    let edge = here.program.with_file_name("phux-edge");
    std::fs::copy(&new, &beside)?;
    std::fs::copy(new.with_file_name("phux-edge"), &edge)?;
    let host = Host::on(here)?;
    let pair = host.invites(&["plan", "--as", "Ana"]);
    let ana = Computer::new()?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    let sees = |when: &str| {
        for way in ["quic", "web"] {
            until_within(Duration::from_secs(20), &format!("{when}, {way}"), || {
                let listed = ana.phux(&["ls", "--remote", way]).ok()?;
                listed.out.contains("plan").then_some(())
            });
        }
    };
    // The same computer twice more, each by one way alone.
    let config = ana.home.path().join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config)?;
    let at = known.find("[[remote]]").ok_or("no entry")?;
    let more: Vec<_> = known[at..]
        .lines()
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with("name ") && !line.starts_with("endpoint "))
        .collect();
    let more = more.join("\n");
    dials(&config, "quic", &format!("quic://{}", host.quic), &more)?;
    dials(&config, "web", &format!("wss://{}", host.web), &more)?;
    sees("before");
    let pid = host.server.id();
    let runs = || std::fs::read_link(format!("/proc/{pid}/exe"));
    for step in ["read fails once", "opened fails once"] {
        puts_next_version(&new, &beside)?;
        puts_next_version(&new.with_file_name("phux-edge"), &edge)?;
        std::fs::write(host.here.socket().with_extension("sock.stops"), step)?;
        let said = host.here.phux(&["upgrade"])?;
        assert_eq!(said.code, Some(2), "{step}: {said:?}");
        sees(step);
        assert!(runs()?.to_string_lossy().ends_with(" (deleted)"), "{step}");
    }
    // One that really takes over has its own, and nothing of the others stays.
    install_over(&new, &beside)?;
    install_over(&new.with_file_name("phux-edge"), &edge)?;
    host.here.does(&["upgrade"])?;
    sees("the next one");
    assert!(runs()?.ends_with("phux-test-server"));
    let found = format!(
        "find '{}' -path '*/builds/*/phux-edge'",
        host.here.home.path().display()
    );
    let kept = std::process::Command::new("sh")
        .args(["-c", &found])
        .output()?;
    assert_eq!(String::from_utf8(kept.stdout)?.lines().count(), 1);
    Ok(())
}
