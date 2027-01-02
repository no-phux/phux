//! Put one desktop app in the place of another, and keep the one before.

use std::fs;
use std::path::{Path, PathBuf};

use phux_client_runtime::release::Build;

use super::super::apply::{STAGING, Staging};
use super::{Layout, built, is_own_dir, layout};

/// Beside the present app, the one that was used with the CLI before this one: `APP`, and in `CLI`
/// the build of the CLI that it was replaced under. `phux update --rollback` brings it back. No name
/// there ends in `.app`, so macOS never opens it.
pub(super) const PREVIOUS: &str = ".phux-blood-previous";
pub(super) const APP: &str = "app";
const CLI: &str = "phux";
/// Where [`swap`] puts the present app in the staging directory.
const ASIDE: &str = "kept";
/// All that is in the directory of a Mac's app.
const CONTENTS: &str = "Contents";
/// Beside `APP`: the present app is still in the directory that it was in before.
const STAYED: &str = "stayed";

/// [`swap`] can rename twice, and what ended it between the two left no app in `place`, only the one
/// aside. The newest of several comes back. Should another update be between its renames now, its
/// second one fails on the app that is there again.
pub(in super::super) fn put_back(place: &Path) -> Option<PathBuf> {
    // Every phux finds it by this name.
    let app = place.join(layout().packed);
    if layout().find(place).is_some()
        || fs::symlink_metadata(&app).err()?.kind() != std::io::ErrorKind::NotFound
    {
        return None;
    }
    let staging = fs::read_dir(place)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(STAGING))
        .map(|entry| entry.path())
        .filter(|staging| is_own_dir(staging) && is_own_dir(&staging.join(ASIDE)))
        .filter(|staging| layout().is_app(&staging.join(ASIDE).join(APP)))
        .max_by_key(|staging| built(&staging.join(ASIDE).join(APP)))?;
    fs::rename(staging.join(ASIDE).join(APP), &app).ok()?;
    let _ = fs::remove_dir_all(&staging);
    Some(app)
}

/// Whether `kept` has an app that was replaced under the CLI `build`.
pub(super) fn kept_under(kept: &Path, build: &Build) -> bool {
    kept.join(APP).is_dir()
        && fs::read_to_string(kept.join(CLI)).is_ok_and(|text| text.trim_end() == build.tag())
}

/// Put `fresh` in the place of `app`, and `app` in `kept`, as replaced under `cli`. One that was
/// kept under the same CLI stays instead: it is the one from before that CLI.
pub(super) fn swap(
    app: &Path,
    fresh: &Path,
    kept: &Path,
    staging: &Staging,
    cli: &Build,
) -> std::io::Result<()> {
    let bundle = staging.path().join(ASIDE);
    let aside = bundle.join(APP);
    fs::create_dir(&bundle)?;
    fs::write(bundle.join(CLI), cli.tag())?;
    if layout().info.is_some() && exchange(&fresh.join(CONTENTS), &app.join(CONTENTS)).is_ok() {
        fs::write(bundle.join(STAYED), "")?;
        fs::rename(fresh, &aside)?;
    } else {
        fs::rename(app, &aside)?;
        if let Err(err) = fs::rename(fresh, app) {
            fs::rename(&aside, app)?;
            return Err(err);
        }
    }
    if kept_under(kept, cli) {
        return Ok(());
    }
    if kept.exists() {
        fs::remove_dir_all(kept)?;
    }
    fs::rename(&bundle, kept)
}

/// The Dock and the login items know a Mac's app by its path, and when nothing is there by its directory. Up to
/// 2.1.0 an update put a new directory in its place, and kept the one they know beside it with the app of before in it.
/// Before `app` gets another name it goes back into that one. There is a whole app at every moment.
pub(super) fn back_in_its_directory(as_on: &Layout, app: &Path) {
    let kept = app.with_file_name(PREVIOUS);
    let before = kept.join(APP);
    if as_on.is_app(&before)
        && !kept.join(STAYED).exists()
        // First, for after a cut between the two that follow the app is in the right one.
        && fs::write(kept.join(STAYED), "").is_ok()
        && exchange(app, &before).is_ok()
    {
        // A Mac may let nobody change what is in an app. Then the new one keeps its own directory.
        if exchange(&app.join(CONTENTS), &before.join(CONTENTS)).is_err() {
            let _ = exchange(app, &before);
        }
    }
}

/// Each gets the place of the other, in one step.
pub(in super::super) fn exchange(one: &Path, other: &Path) -> rustix::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE)
}
