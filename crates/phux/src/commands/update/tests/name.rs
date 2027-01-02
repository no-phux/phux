//! How an installed app is called. These are a Mac's names, and the rules are tried on every system.
use std::os::unix::fs::MetadataExt as _;

use super::desktop::Tested;
use super::*;
use crate::commands::update::desktop::{Done, MACOS, exchange, give_back, take, tidy_menu};

const NAMED: &str = "Phux.app";
const FORMER: &str = "Phux Blood.app";
const ASIDE: &str = ".phux-older-app";
const KEPT: &str = ".phux-blood-previous/app";

pub(super) fn seed_info(app: &Path, id: &str) -> std::io::Result<()> {
    let info = app.join("Contents/Info.plist");
    let text = format!("<dict>\n\t<key>CFBundleIdentifier</key>\n\t<string>{id}</string>\n</dict>");
    fs::create_dir_all(app.join("Contents"))?;
    fs::write(info, text)
}

/// A Mac's app of ours in `place`, of the build `marker`.
fn ours(place: &Path, name: &str, marker: &str) -> std::io::Result<PathBuf> {
    let app = place.join(name);
    seed_info(&app, "sh.phux.blood")?;
    fs::create_dir_all(app.join("Contents/Resources"))?;
    fs::write(app.join("Contents/Resources/phux-build"), marker)?;
    Ok(app)
}

fn marker(place: &Path, name: &str) -> Option<String> {
    fs::read_to_string(place.join(name).join("Contents/Resources/phux-build")).ok()
}

fn named(place: &Path) -> Done {
    let mut done = Done::default();
    take(&MACOS, place, &mut done);
    done
}

fn names(place: &Path) -> std::io::Result<Vec<String>> {
    let all = fs::read_dir(place)?.map(|one| Ok(one?.file_name().to_string_lossy().into_owned()));
    let mut all: Vec<_> = all.collect::<std::io::Result<_>>()?;
    all.sort();
    Ok(all)
}

#[test]
fn an_app_with_its_former_name_gets_the_one_of_now() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    let before = fs::metadata(ours(place, FORMER, "app")?)?.ino();
    let done = named(place);
    assert!(done.renamed && !done.older_went);
    assert!(done.said[0].contains("/Phux.app now; if it is open, quit it and open it again"));
    assert_eq!(names(place)?, [NAMED]);
    assert_eq!(MACOS.find(place), Some(place.join(NAMED)));
    assert_eq!(fs::metadata(place.join(NAMED))?.ino(), before);
    assert!(named(place).said.is_empty(), "once is enough");
    Ok(())
}

/// A phux up to 2.1.0 put a new directory there. The Dock knows the one from before.
#[test]
fn the_app_goes_back_into_the_directory_that_the_dock_knows() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    let known = fs::metadata(ours(place, KEPT, "old")?)?.ino();
    ours(place, FORMER, "new")?;
    assert!(named(place).renamed);
    assert_eq!(fs::metadata(place.join(NAMED))?.ino(), known);
    assert_eq!(marker(place, NAMED).as_deref(), Some("new"));
    assert_eq!(marker(place, KEPT).as_deref(), Some("old"));
    // The next time it is there already.
    fs::rename(place.join(NAMED), place.join(FORMER))?;
    assert!(named(place).renamed);
    assert_eq!(fs::metadata(place.join(NAMED))?.ino(), known);
    Ok(())
}

/// Blood's last phux knows no new name. It puts next's app there, and the phux of next names it.
#[test]
fn an_app_of_the_channel_blood_gets_the_name_on_next() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    let blood = format!("blood.{}\n", "a".repeat(40));
    let next = format!("next.{}\n", "b".repeat(40));
    let known = fs::metadata(ours(place, KEPT, &blood)?)?.ino();
    ours(place, FORMER, &next)?;
    assert!(named(place).renamed);
    assert_eq!(names(place)?, [".phux-blood-previous", NAMED]);
    assert_eq!(fs::metadata(place.join(NAMED))?.ino(), known);
    assert_eq!(marker(place, NAMED), Some(next));
    assert_eq!(marker(place, KEPT), Some(blood));
    // And its former name on the way back.
    let old = place.join("phux");
    fs::write(&old, b"words of blood's last phux")?;
    assert!(give_back(&MACOS, place, &old).is_some());
    assert_eq!(MACOS.find(place), Some(place.join(FORMER)));
    Ok(())
}

/// Each of the steps before the new name can be the last one.
#[test]
fn an_end_between_two_steps_leaves_a_whole_app() -> Tested {
    let steps: [&[(&str, &str)]; 2] = [
        &[(FORMER, KEPT)],
        &[
            (FORMER, KEPT),
            (
                "Phux Blood.app/Contents",
                ".phux-blood-previous/app/Contents",
            ),
        ],
    ];
    for steps in steps {
        let dir = tempfile::tempdir()?;
        let place = dir.path();
        ours(place, KEPT, "old")?;
        ours(place, FORMER, "new")?;
        seed_info(&place.join(NAMED), "sh.phux.rune")?;
        fs::rename(place.join(NAMED), place.join(ASIDE))?;
        fs::write(place.join(".phux-blood-previous/stayed"), "")?;
        for (one, other) in steps {
            exchange(&place.join(one), &place.join(other))?;
            assert_eq!(MACOS.find(place), Some(place.join(FORMER)));
        }
        named(place);
        assert_eq!(names(place)?, [".phux-blood-previous", ASIDE, NAMED]);
        assert!(marker(place, NAMED).is_some() && marker(place, KEPT).is_some());
    }
    Ok(())
}

#[test]
fn the_older_app_is_put_aside_and_kept_whole() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    ours(place, FORMER, "app")?;
    for name in [NAMED, "Phux Rune.app"] {
        seed_info(&place.join(name), "sh.phux.rune")?;
        fs::write(place.join(name).join("file"), name)?;
    }
    let done = named(place);
    assert!(done.renamed && done.older_went);
    assert_eq!(names(place)?, [ASIDE, ".phux-older-app-2", NAMED]);
    assert_eq!(marker(place, NAMED).as_deref(), Some("app"));
    assert_eq!(fs::read_to_string(place.join(ASIDE).join("file"))?, NAMED);
    assert!(
        done.said[0].contains("/.phux-older-app; delete it when you like"),
        "{:?}",
        done.said
    );
    Ok(())
}

#[test]
fn nothing_is_touched_where_there_is_no_app_of_ours() -> Tested {
    let dir = tempfile::tempdir()?;
    seed_info(&dir.path().join(NAMED), "sh.phux.rune")?;
    assert!(named(dir.path()).said.is_empty());
    assert_eq!(names(dir.path())?, [NAMED]);
    Ok(())
}

/// Its name alone says nothing.
#[test]
fn what_is_not_ours_keeps_its_name() -> Tested {
    for case in ["foreign", "link", "empty", "file"] {
        let dir = tempfile::tempdir()?;
        let place = dir.path();
        let app = ours(place, FORMER, "app")?;
        let there = place.join(NAMED);
        match case {
            "foreign" => seed_info(&there, "org.other")?,
            "link" => {
                let elsewhere = place.join("older");
                seed_info(&elsewhere, "sh.phux.rune")?;
                std::os::unix::fs::symlink(elsewhere, &there)?;
            }
            "empty" => fs::create_dir(&there)?,
            _ => fs::write(&there, "")?,
        }
        let before = names(place)?;
        let done = named(place);
        assert!(!done.renamed && !done.older_went, "{case}");
        assert!(
            done.said[0].contains("is not ours and stays"),
            "{:?}",
            done.said
        );
        assert!(
            done.said[0].contains("move the other one away"),
            "{:?}",
            done.said
        );
        assert_eq!(names(place)?, before, "{case}");
        assert_eq!(MACOS.find(place), Some(app), "{case}");
    }
    Ok(())
}

#[test]
fn of_two_copies_the_one_with_the_name_stays() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    ours(place, NAMED, "one")?;
    ours(place, FORMER, "two")?;
    assert!(named(place).said[0].contains("a second copy"));
    assert_eq!(names(place)?, [ASIDE, NAMED]);
    assert_eq!(marker(place, NAMED).as_deref(), Some("one"));
    Ok(())
}

/// What was updated to goes away, and one that knows only the former name is there again.
#[test]
fn after_the_way_back_an_older_phux_finds_the_app() -> Tested {
    let dir = tempfile::tempdir()?;
    let place = dir.path();
    let (new, old) = (place.join("new"), place.join("old"));
    fs::write(&new, b"\0words .phux-older-app\0")?;
    fs::write(&old, b"\0words Phux.app\0")?;
    ours(place, NAMED, "app")?;
    assert_eq!(give_back(&MACOS, place, &new), None);
    assert_eq!(give_back(&MACOS, place, &place.join("gone")), None);
    let said = give_back(&MACOS, place, &old).ok_or("nothing said")?;
    assert!(
        said.contains("Phux Blood.app, so it has that name again"),
        "{said}"
    );
    assert_eq!(marker(place, FORMER).as_deref(), Some("app"));
    // And forward again.
    assert!(named(place).renamed);
    // Something else there is no app of ours, and stays.
    fs::write(place.join(FORMER), "mine")?;
    let said = give_back(&MACOS, place, &old).ok_or("nothing said")?;
    assert!(said.contains("can't update the app"), "{said}");
    assert_eq!(fs::read_to_string(place.join(FORMER))?, "mine");
    assert_eq!(marker(place, NAMED).as_deref(), Some("app"));
    Ok(())
}

#[test]
fn on_linux_one_entry_of_the_menu_is_phux() -> Tested {
    let dir = tempfile::tempdir()?;
    let entries = dir.path();
    let older = entries.join("sh.phux.rune.desktop");
    fs::write(&older, "older")?;
    let mut done = Done::default();
    tidy_menu(entries, &mut done);
    assert!(
        done.said.is_empty() && older.exists(),
        "without ours it stays"
    );
    let entry = entries.join("sh.phux.blood.desktop");
    fs::write(
        &entry,
        "[Desktop Entry]\nName=Phux Blood\nExec=\"/x/phux-blood\" %U\n",
    )?;
    tidy_menu(entries, &mut done);
    assert_eq!(
        fs::read_to_string(&entry)?,
        "[Desktop Entry]\nName=Phux\nExec=\"/x/phux-blood\" %U\n"
    );
    assert!(done.older_went && done.said.len() == 1);
    assert_eq!(names(entries)?, [ASIDE, "sh.phux.blood.desktop"]);
    assert_eq!(fs::read_to_string(entries.join(ASIDE))?, "older");
    // A link is somebody's own doing.
    std::os::unix::fs::symlink("elsewhere", &older)?;
    let mut again = Done::default();
    tidy_menu(entries, &mut again);
    assert!(again.said.is_empty());
    Ok(())
}
