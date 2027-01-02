//! A dry run changes nothing, and says what there is.
use super::desktop::{APP_SHA, Tested, built_at, program, publish_app, seed_app, update_from};
use super::put_back::cut_off;
use super::*;
use crate::commands::update::desktop::{find, mend};

/// Every file and directory below `place`, with its time and what is in it.
fn all_of(place: &Path) -> std::io::Result<Vec<(PathBuf, std::time::SystemTime, Vec<u8>)>> {
    let mut all = vec![(place.to_owned(), place.metadata()?.modified()?, Vec::new())];
    for entry in fs::read_dir(place)? {
        let path = entry?.path();
        if path.is_dir() {
            all.extend(all_of(&path)?);
        } else {
            all.push((path.clone(), path.metadata()?.modified()?, fs::read(&path)?));
        }
    }
    all.sort();
    Ok(all)
}

/// phux is current, its channel's file still says blood, and the app is not current.
#[test]
fn a_dry_run_with_a_current_phux_changes_no_file() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    fs::write(bin.join(".phux-channel"), "blood\n")?;
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "next.before")?;
    built_at(&app, 1)?;
    let published = tempfile::tempdir()?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, published.path(), Channel::Next, NEXT_SHA);
    let tag = format!("next.{APP_SHA}");
    publish_app(
        &mut fake,
        published.path(),
        Channel::Next,
        &tag,
        RELEASE_SEED,
    )?;
    let current = Build::Commit(Channel::Next, NEXT_SHA.to_owned());
    let run =
        |opts: &UpdateOpts| update_from(current.clone(), &fake, &bin, Some(app.clone()), opts);
    let renamed = "the blood channel is called next now";

    let before = all_of(scratch.path())?;
    let dry = run(&UpdateOpts {
        dry_run: true,
        ..opts()
    })?;
    assert_eq!(all_of(scratch.path())?, before);
    assert_eq!(dry.action, Action::UpToDate);
    assert_eq!(dry.document()["channel_was"], "blood");
    let said = dry.lines().join("\n");
    assert!(!said.contains(renamed), "{said}");
    assert!(said.contains("a newer Phux Blood is ready"), "{said}");

    let done = run(&opts())?;
    let said = done.lines().join("\n");
    assert!(said.contains(renamed), "{said}");
    assert_eq!(program(&app)?, "new\n");
    assert_eq!(fs::read_to_string(bin.join(".phux-channel"))?, "next\n");
    Ok(())
}

#[test]
fn neither_a_check_nor_a_dry_run_puts_an_app_back() -> Tested {
    let scratch = tempfile::tempdir()?;
    let (bin, place) = (seed_bin(scratch.path()), scratch.path().join("apps"));
    fs::create_dir(&place)?;
    fs::write(
        bin.join(".phux-blood-app"),
        format!("{}\n", place.display()),
    )?;
    let left = cut_off(&place, ".phux-update-7-7", "mine")?;
    let dry = UpdateOpts {
        dry_run: true,
        ..opts()
    };
    for looks in [check(), dry] {
        mend(Some(&bin), &looks);
        assert!(left.is_dir() && find(&place).is_none(), "{looks:?}");
    }
    mend(Some(&bin), &opts());
    assert!(find(&place).is_some());
    Ok(())
}
