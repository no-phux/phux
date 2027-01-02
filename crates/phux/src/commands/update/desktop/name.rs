//! How the installed app is called. On a Mac it was `Phux Blood.app` up to 2.1.0. It is `Phux.app` now, which
//! the app before it had, and that one is put aside. On Linux only the two menu entries meet.
//!
//! A bundle id says whose an app is, never its name. Nothing is deleted.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use super::{Layout, is_own_dir, swap};

/// What was done for a name.
#[derive(Default)]
pub(in super::super) struct Done {
    /// For the person, a line each.
    pub(in super::super) said: Vec<String>,
    pub(in super::super) renamed: bool,
    pub(in super::super) older_went: bool,
}

pub(super) const OURS: &str = "sh.phux.blood";
/// The desktop app before this one, which goes on with no phux 2.0.
const OLDER: &str = "sh.phux.rune";
const OLDER_NAMES: [&str; 2] = ["Phux.app", "Phux Rune.app"];
/// What the older app is called when it is put aside. No name there ends in `.app`, so macOS never opens it. A phux
/// without these words in it looks for the app by its former name only.
const ASIDE: &str = ".phux-older-app";

/// The bundle id in an `Info.plist`, which is XML in ours.
pub(super) fn bundle_id(info: &Path) -> Option<String> {
    crate::commands::doctor::too_old::plist_text(info, "CFBundleIdentifier")
}

/// Give the app in `place` its name.
pub(in super::super) fn take(as_on: &Layout, place: &Path, done: &mut Done) {
    let (named, former) = (place.join(as_on.name), place.join(as_on.packed));
    if as_on.info.is_none() || as_on.find(place).is_none() {
        return;
    }
    for name in OLDER_NAMES {
        let app = place.join(name);
        if is_older(&app) {
            let went = put_aside(&app, place);
            done.older_went |= went.is_ok();
            done.said.push(match went {
                Ok(to) => format!(
                    "the older app {} does not work with phux 2.0 and is put aside as {}; delete it when you like",
                    app.display(),
                    to.display()
                ),
                Err(err) => format!("could not put the older app {} aside: {err}", app.display()),
            });
        }
    }
    if !as_on.is_app(&former) {
        return;
    }
    done.said.push(if as_on.is_app(&named) {
        match put_aside(&former, place) {
            Ok(to) => format!("a second copy, {}, is put aside as {}; delete it when you like", former.display(), to.display()),
            Err(err) => format!("could not put the second copy {} aside: {err}", former.display()),
        }
    } else if is_free(&named) {
        swap::back_in_its_directory(as_on, &former);
        let renamed = fs::rename(&former, &named);
        done.renamed = renamed.is_ok();
        match renamed {
            Ok(()) => format!("the app is {} now; if it is open, quit it and open it again", named.display()),
            Err(err) => format!("could not rename {} to {}: {err}", former.display(), as_on.name),
        }
    } else {
        format!(
            "{} is not ours and stays, so the app stays {}; move the other one away and run `phux update` again",
            named.display(),
            former.display()
        )
    });
}

/// After another phux was put at `program`: one that knows only the former name finds the app by it again.
pub(in super::super) fn give_back(as_on: &Layout, place: &Path, program: &Path) -> Option<String> {
    let (named, former) = (place.join(as_on.name), place.join(as_on.packed));
    if as_on.info.is_none() || !as_on.is_app(&named) || knows_the_name(program) {
        return None;
    }
    let renamed = if is_free(&former) {
        fs::rename(&named, &former).map_err(|err| err.to_string())
    } else {
        Err(format!("something else is {}", former.display()))
    };
    Some(match renamed {
        Ok(()) => format!(
            "this phux knows the app as {}, so it has that name again",
            former.display()
        ),
        Err(why) => format!(
            "this phux can't update the app, which it looks for as {}: {why}",
            former.display()
        ),
    })
}

/// Whether the phux at `program` finds `Phux.app`. One that can't be read is taken for a new one: nothing is renamed.
fn knows_the_name(program: &Path) -> bool {
    // So these words are in this program as they are, and not only in its instructions.
    let words = std::hint::black_box(ASIDE).as_bytes();
    fs::read(program).map_or(true, |bytes| {
        bytes.windows(words.len()).any(|at| at == words)
    })
}

/// The older app, of whoever runs this, and no link to one.
fn is_older(app: &Path) -> bool {
    is_own_dir(app)
        && is_mine(app)
        && bundle_id(&app.join("Contents/Info.plist")).as_deref() == Some(OLDER)
}

fn is_mine(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|met| met.uid() == nix::unistd::geteuid().as_raw())
}

fn is_free(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

fn put_aside(path: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    let numbered = (2..100).map(|n| format!("{ASIDE}-{n}"));
    let mut names = std::iter::once(ASIDE.to_owned())
        .chain(numbered)
        .map(|name| dir.join(name));
    let to = names
        .find(|to| is_free(to))
        .ok_or(std::io::ErrorKind::AlreadyExists)?;
    fs::rename(path, &to)?;
    Ok(to)
}

/// On Linux both apps would be Phux in the menu. In `entries` ours gets that name, and the older one is put aside.
pub(in super::super) fn tidy_menu(entries: &Path, done: &mut Done) {
    let ours = entries.join(format!("{OURS}.desktop"));
    let Ok(entry) = fs::read_to_string(&ours) else {
        return;
    };
    let named = entry.replace("\nName=Phux Blood\n", "\nName=Phux\n");
    if named != entry && is_mine(&ours) {
        let next = entries.join(".phux-blood-entry");
        let _ = fs::write(&next, named).and_then(|()| fs::rename(&next, &ours));
    }
    let older = entries.join(format!("{OLDER}.desktop"));
    let is_file = fs::symlink_metadata(&older).is_ok_and(|met| met.is_file());
    if !is_file || !is_mine(&older) {
        return;
    }
    let went = put_aside(&older, entries);
    done.older_went |= went.is_ok();
    done.said.push(match went {
        Ok(to) => format!(
            "the menu entry of the older app is put aside as {}; its program stays where it is",
            to.display()
        ),
        Err(err) => format!(
            "could not put the menu entry {} aside: {err}",
            older.display()
        ),
    });
}
