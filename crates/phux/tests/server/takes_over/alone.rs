//! Where no program of before could go on, being slow is no reason to give up
//! the store, and one terminal is none to give up the others.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, Instant};

use super::{Site, Tested, blocks};
use crate::cli::{phux, shows, with};
use crate::page::ends::children;
use crate::server::{Server, until};

/// Another file of the same program, as an update puts it there, and an upgrade
/// to it that fails. A Mac starts no file that is gone. There the phux that asks
/// doesn't say that the one before went on.
fn goes_back(site: &Site, stops: &str) -> Tested {
    let installed = site.installed.with_file_name("phux-test-server");
    if cfg!(target_os = "macos") {
        std::fs::rename(&installed, installed.with_extension("before"))?;
    } else {
        std::fs::remove_file(installed)?;
    }
    site.update(false)?;
    site.stops(stops)?;
    if cfg!(target_os = "macos") {
        phux(&site.server, &["upgrade"]);
    } else {
        site.upgrade_in_vain();
    }
    Ok(())
}

/// It has all that it had, in the store that it had.
fn goes_on(site: &Site, at: &str, before: &[String]) {
    phux(&site.server, &["send-keys", at, "still here", "Enter"]).ok();
    shows(&site.server, at, "still here");
    assert_eq!(blocks(site), before);
    assert_eq!(site.stores("v2-"), 0, "a store beside its own");
}

/// As of a package, which keeps no old program.
#[test]
fn a_slow_trial_costs_time_and_no_session() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    let before = blocks(&site);
    site.update(false)?;
    site.stops("tried there hangs")?;
    site.upgrade();
    assert!(site.is_the_new_one());
    goes_on(&site, &at, &before);
    Ok(())
}

/// The one that it goes back to tries it too, on the same busy computer.
#[test]
fn who_goes_back_to_itself_may_be_slow_too() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(false)?;
    site.upgrade();
    let before = blocks(&site);
    goes_back(&site, "tried there hangs")?;
    goes_on(&site, &at, &before);
    Ok(())
}

#[test]
fn one_that_hangs_gives_all_back_to_itself() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(false)?;
    site.upgrade();
    let before = blocks(&site);
    goes_back(&site, "opened hangs once")?;
    goes_on(&site, &at, &before);
    let began = Instant::now();
    let said = phux(&site.server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("or at once if you remove"), "{said:?}");
    assert!(began.elapsed() < Duration::from_secs(10));
    goes_on(&site, &at, &before);
    Ok(())
}

/// It would end this process, and every other one with it. A fault in Blood ends
/// a program with a code, and one below it with a signal. Who is left out hears
/// that its terminal is gone, and is waited for.
#[test]
fn a_terminal_that_crashes_it_takes_no_other_along() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    for name in ["one", "two", "three"] {
        with(&site.server, name, &["cat"]);
    }
    site.update(false)?;
    site.stops("screen 0 traps\nscreen 2 crashes")?;
    site.upgrade();
    assert!(site.is_the_new_one());
    phux(&site.server, &["send-keys", "@1", "still here", "Enter"]).ok();
    shows(&site.server, "@1", "still here");
    let listed = phux(&site.server, &["ls"]);
    assert!(listed.out.contains("went-on"), "{listed:?}");
    assert_ne!(phux(&site.server, &["snapshot", "@2"]).code, Some(0));
    until("the others are gone", || {
        let all = children(site.server.pid()).into_iter();
        (all.filter(|(_, args)| args.contains("cat")).count() == 1).then_some(())
    });
    Ok(())
}

/// The one before says no word of the lock of the store. It would wait for the
/// one that its own process has, and then everything there ends.
#[test]
fn nobody_goes_back_to_one_that_is_too_old_for_the_lock() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    let kept = site.installed.with_file_name(".phux-update-backup");
    std::fs::rename(kept.join("phux"), kept.join("real"))?;
    let script = format!(
        "#!/bin/sh\n[ -n \"$PHUX_PROBE_UPGRADE_BLOB\" ] || exec '{0}' \"$@\"\n\
         '{0}' \"$@\" | grep -v upgrade-store-lock-taken-over\n",
        kept.join("real").display(),
    );
    std::fs::write(kept.join("phux"), script)?;
    std::fs::set_permissions(kept.join("phux"), Permissions::from_mode(0o755))?;
    site.stops("opened fails")?;
    site.upgrade();
    assert!(site.is_the_new_one());
    phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&site.server, &at, "still here");
    Ok(())
}

/// So launchd and cron start it. What runs in it finds such a folder on a Mac,
/// which has one for each person.
#[test]
fn a_start_without_a_temporary_folder_is_none_the_worse() -> Tested {
    let Some(mut site) = Site::new("")? else {
        return Ok(());
    };
    assert!(site.server.end().success());
    let home = std::mem::replace(&mut site.server.home, tempfile::tempdir()?);
    site.server = Server::without_temp(home, &site.installed);
    let at = with(&site.server, "work", &["cat"]);
    let before = blocks(&site);
    site.update(true)?;
    site.upgrade();
    assert!(site.is_the_new_one());
    goes_on(&site, &at, &before);
    assert!(site.server.end().success());
    let home = std::mem::replace(&mut site.server.home, tempfile::tempdir()?);
    site.server = Server::without_temp(home, &site.installed);
    assert!(site.is_the_new_one());
    let says = "[ -d \"$TMPDIR\" ] && echo has one || echo has none; cat";
    let at = with(&site.server, "new", &["/bin/sh", "-c", says]);
    let has = if cfg!(target_os = "macos") {
        "has one"
    } else {
        "has none"
    };
    shows(&site.server, &at, has);
    Ok(())
}
