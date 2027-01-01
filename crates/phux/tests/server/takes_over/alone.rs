//! Where no program of before could go on, being slow is no reason to give up
//! the store, and one terminal is none to give up the others.

use std::time::{Duration, Instant};

use super::{Site, Tested, blocks};
use crate::cli::{phux, shows, with};

/// Another file of the same program, as an update puts it there.
fn puts_another(site: &Site) -> Tested {
    std::fs::remove_file(site.installed.with_file_name("phux-test-server"))?;
    Ok(site.update(false)?)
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
    puts_another(&site)?;
    site.stops("tried there hangs")?;
    site.upgrade_in_vain();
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
    puts_another(&site)?;
    site.stops("opened hangs once")?;
    site.upgrade_in_vain();
    goes_on(&site, &at, &before);
    let began = Instant::now();
    let said = phux(&site.server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("or at once if you remove"), "{said:?}");
    assert!(began.elapsed() < Duration::from_secs(10));
    goes_on(&site, &at, &before);
    Ok(())
}

/// It would end this process, and every other one with it.
#[test]
fn a_terminal_that_crashes_it_takes_no_other_along() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    for name in ["one", "two", "three"] {
        with(&site.server, name, &["cat"]);
    }
    site.update(false)?;
    site.stops("screen 0 crashes\nscreen 2 crashes")?;
    site.upgrade();
    assert!(site.is_the_new_one());
    phux(&site.server, &["send-keys", "@1", "still here", "Enter"]).ok();
    shows(&site.server, "@1", "still here");
    let listed = phux(&site.server, &["ls"]);
    assert!(listed.out.contains("went-on"), "{listed:?}");
    assert_ne!(phux(&site.server, &["snapshot", "@2"]).code, Some(0));
    Ok(())
}
