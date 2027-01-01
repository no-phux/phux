//! A program that told the old server how to begin again is tried once by the
//! new one when a person says so, and its shell follows it.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use phux_client_core::blocks::Request;

use super::{Tested, blocks, folder, runs};
use crate::goes_on::{EDITOR, review};
use crate::line::Computer;
use crate::person::configure;
use crate::server::until;

/// What is tried again, if `is_on`.
fn sets(here: &Computer, is_on: bool) -> Tested {
    let ed = here.home.path().join("ed");
    let ed = ed.to_str().ok_or("no text")?;
    let text = format!(
        "[defaults]\nshell = \"/bin/sh\"\n[restore]\nprogram-resume = {is_on}\n\
         [[restore.trust]]\ncommand = \"{}\"\n",
        ed.display()
    );
    configure(here.home.path(), &text)?;
    Ok(())
}

/// The old server, which has the program on record, has ended.
fn left_with_one() -> Result<Computer, Box<dyn Error>> {
    let here = Computer::new()?;
    let home = here.home.path();
    let ed = home.join("ed");
    fs::write(&ed, EDITOR)?;
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o755))?;
    let ed = ed.to_str().ok_or("no text")?;
    sets(&here, true)?;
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
    Ok(here)
}

fn ran(here: &Computer) -> String {
    fs::read_to_string(here.home.path().join("ran")).unwrap_or_default()
}

/// A person says so, in the only block of the session.
fn begins(here: &Computer) -> Tested {
    let (mut client, tiles) = blocks(here, "work")?;
    assert!(review(&mut client, tiles[0])?.needs_owner);
    let view = client.mirror.view().ok_or("no view")?;
    let seen = view.block(tiles[0]).ok_or("no block")?.revision;
    client.done(&Request::run_again(tiles[0], seen, None));
    runs(&mut client, tiles[0]);
    Ok(())
}

#[test]
fn a_program_that_told_the_old_server_how_is_tried_once_in_its_shell() -> Tested {
    if nix::unistd::geteuid().is_root() {
        return Ok(());
    }
    let here = left_with_one()?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    // It may still have run there, so it waits for a person.
    assert_eq!(ran(&here), "ed new\n");
    begins(&here)?;
    let all = "ed new\ned done\n";
    until("it is tried", || (ran(&here) == all).then_some(()));
    // It is over, and its shell is where it was.
    let at = here.phux(&["run", "work", "pwd"])?;
    assert!(at.out.contains("/there"), "{at:?}");
    here.stops()?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    let (mut client, tiles) = blocks(&here, "work")?;
    runs(&mut client, tiles[0]);
    assert_eq!(ran(&here), all, "once");
    Ok(())
}

/// 2.0.0 to 2.0.2 began only the shell. What ran in it since is not known, so
/// it comes back as a shell by itself, and the program is not tried any more.
#[test]
fn a_pane_whose_shell_began_without_it_comes_back_as_a_shell() -> Tested {
    if nix::unistd::geteuid().is_root() {
        return Ok(());
    }
    let here = left_with_one()?;
    sets(&here, false)?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    begins(&here)?;
    here.stops()?;
    sets(&here, true)?;
    for _ in 0..2 {
        here.does(&["server", "--ensure", "--no-seed"])?;
        let (mut client, tiles) = blocks(&here, "work")?;
        runs(&mut client, tiles[0]);
        here.does(&["run", "work", "true"])?;
        assert_eq!(ran(&here), "ed new\n");
        here.stops()?;
    }
    Ok(())
}
