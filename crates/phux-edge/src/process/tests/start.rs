//! What `phuxd` starts it with.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use super::super::start::{Asked, around};
use super::Tested;

#[test]
fn each_word_is_known_and_has_its_value() -> Tested {
    let of = |words: &[&str]| Asked::of(words.iter().map(Into::into));
    let asked = of(&[
        "--socket",
        "/a",
        "--quic",
        "127.0.0.1:0",
        "--phux",
        "/b/phux",
        "--resume",
    ])?;
    let expected = Asked {
        socket: "/a".into(),
        quic: Some(([127, 0, 0, 1], 0).into()),
        phux: Some("/b/phux".into()),
        resumes: true,
        ..Asked::default()
    };
    assert_eq!(asked, expected);
    for bad in [
        &["--quic", "127.0.0.1:0"][..],
        &["--socket"],
        &["--socket", "/a", "--phux"],
        &["--socket", "/a", "--quic", "here"],
        &["--socket", "/a", "--hub"],
    ] {
        assert!(of(bad).is_err(), "{bad:?}");
    }
    Ok(())
}

/// The program may lie where no other one is, so it is told which `phux` keeps
/// the mail and claims, and never looks for one.
#[test]
fn the_keeper_is_the_phux_that_it_is_told_of() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let (phux, started) = (dir.path().join("another name"), dir.path().join("started"));
    let script = format!("#!/bin/sh\necho \"$1\" > '{}'\n", started.display());
    std::fs::write(&phux, script)?;
    std::fs::set_permissions(&phux, std::fs::Permissions::from_mode(0o700))?;
    let socket = Path::new("/nowhere/phux2.sock");
    let store = around(socket, Some(phux))?.work_store.ok_or("no store")?;
    // This one keeps nothing.
    assert!(store.claims(phux_work::ClaimFilter::default()).is_err());
    assert_eq!(std::fs::read_to_string(&started)?, "keeper\n");
    assert!(around(socket, None)?.work_store.is_none());
    Ok(())
}
