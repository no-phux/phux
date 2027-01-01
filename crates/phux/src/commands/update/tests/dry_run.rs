//! A dry run changes nothing, and says what there is.
use super::desktop::{Tested, update_from};
use super::*;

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

/// phux is current and its channel's file still says blood.
#[test]
fn a_dry_run_with_a_current_phux_changes_no_file() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    fs::write(bin.join(".phux-channel"), "blood\n")?;
    let published = tempfile::tempdir()?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, published.path(), Channel::Next, NEXT_SHA);
    let current = Build::Commit(Channel::Next, NEXT_SHA.to_owned());
    let run = |opts: &UpdateOpts| update_from(current.clone(), &fake, &bin, None, opts);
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

    let said = run(&opts())?.lines().join("\n");
    assert!(said.contains(renamed), "{said}");
    assert_eq!(fs::read_to_string(bin.join(".phux-channel"))?, "next\n");
    Ok(())
}
