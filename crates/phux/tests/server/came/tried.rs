//! A program that told the old server how to begin again is tried once by the
//! new one when a person says so, and its shell follows it.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use phux_client_core::blocks::Request;

use super::{Tested, blocks, folder, runs};
use crate::goes_on::{EDITOR, review};
use crate::line::Computer;
use crate::person::configure;
use crate::server::until;

#[test]
fn a_program_that_told_the_old_server_how_is_tried_once_in_its_shell() -> Tested {
    if nix::unistd::geteuid().is_root() {
        return Ok(());
    }
    let here = Computer::new()?;
    let home = here.home.path();
    let ed = home.join("ed");
    fs::write(&ed, EDITOR)?;
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o755))?;
    let ed = ed.to_str().ok_or("no text")?;
    let text = format!(
        "[defaults]\nshell = \"/bin/sh\"\n[restore]\nprogram-resume = true\n\
         [[restore.trust]]\ncommand = {ed:?}\n"
    );
    configure(home, &text)?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let in_old = |args: &[&str]| here.does(&[&["--socket", old], args].concat());
    here.starts_1x()?;
    in_old(&["new", "--json", "-s", "work"])?;
    in_old(&["send-keys", "work", &format!("{ed} new done"), "Enter"])?;
    until("the old one has it on record", || {
        let files = fs::read_dir(folder(&here)).ok()?;
        let mark = b"program_resume\":{";
        let has = |path| {
            let bytes = fs::read(path).unwrap_or_default();
            bytes.windows(mark.len()).any(|part| part == mark)
        };
        files.flatten().any(|file| has(file.path())).then_some(())
    });
    in_old(&["server", "stop", "--yes"])?;

    let ran = || fs::read_to_string(home.join("ran")).unwrap_or_default();
    here.does(&["server", "--ensure", "--no-seed"])?;
    // It may still have run there, so it waits for a person.
    let (mut client, tiles) = blocks(&here, "work")?;
    assert!(review(&mut client, tiles[0])?.needs_owner);
    assert_eq!(ran(), "ed new\n");
    let view = client.mirror.view().ok_or("no view")?;
    let seen = view.block(tiles[0]).ok_or("no block")?.revision;
    client.done(&Request::run_again(tiles[0], seen, None));
    // The server in Rust begins only its shell.
    let tries = std::env::var_os("PHUX_TEST_SERVER").is_some();
    let all = if tries {
        "ed new\ned done\n"
    } else {
        "ed new\n"
    };
    until("it is tried", || (ran() == all).then_some(()));
    runs(&mut client, tiles[0]);
    // It is over, and its shell is where it was.
    let at = here.phux(&["run", "work", "pwd"])?;
    assert!(at.out.contains("/there"), "{at:?}");
    here.stops()?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    let (mut client, tiles) = blocks(&here, "work")?;
    runs(&mut client, tiles[0]);
    assert_eq!(ran(), all, "once");
    Ok(())
}
