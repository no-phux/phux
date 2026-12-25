//! Keep Phux Blood, the desktop app in Blood, on the build of the CLI.
//!
//! The app is published beside the CLI from the same commit
//! (`phux-desktop-<release>-<target>.tar.gz`), and only an app that is
//! already installed is replaced. The app checks nothing itself: it runs
//! `phux update`, so the one gate is the one here. A release key signed the
//! digest, and the bytes match it. A macOS app must be notarized by Apple too.

use std::fs;
use std::path::{Path, PathBuf};

use phux_client_runtime::release::{Asset, Build, Channel};

use super::apply::Staging;
use super::{UpdateEnv, UpdateError, server_bundle};

/// Where an app says which build it is, and how its directory is named.
struct Layout {
    name: &'static str,
    build: &'static str,
    program: &'static str,
}

const MACOS: Layout = Layout {
    name: "Phux Blood.app",
    build: "Contents/Resources/phux-build",
    program: "Contents/MacOS/phux-blood",
};
const LINUX: Layout = Layout {
    name: "phux-blood",
    build: "phux-build",
    program: "phux-blood",
};

const fn layout() -> &'static Layout {
    if cfg!(target_os = "macos") {
        &MACOS
    } else {
        &LINUX
    }
}

/// What became of the installed app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Desktop {
    /// Replaced; a running one is the old one until it is opened again.
    Updated,
    /// Already the CLI's build.
    Current,
    /// Left as it was.
    Failed(String),
}

impl Desktop {
    /// The `--json` record: a stable token and why it failed.
    pub(super) fn document(&self) -> serde_json::Value {
        let (result, detail) = match self {
            Self::Updated => ("updated", None),
            Self::Current => ("current", None),
            Self::Failed(why) => ("failed", Some(why)),
        };
        serde_json::json!({"result": result, "detail": detail})
    }

    /// The human line, when there is something to say.
    pub(super) fn line(&self) -> Option<String> {
        match self {
            Self::Updated => {
                Some("desktop:  Phux Blood updated; quit it and open it again".to_owned())
            }
            Self::Current => None,
            Self::Failed(why) => Some(format!("desktop:  Phux Blood was not updated ({why})")),
        }
    }
}

/// The app where the installer puts it, for this user.
pub(super) fn installed() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let places = if cfg!(target_os = "macos") {
        vec![
            Some(PathBuf::from("/Applications")),
            home.map(|home| home.join("Applications")),
        ]
    } else {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|data| data.is_absolute());
        vec![data.or_else(|| home.map(|home| home.join(".local/share")))]
    };
    places.into_iter().flatten().find_map(|place| find(&place))
}

/// The app in `place`: a directory of its own that names its build.
pub(super) fn find(place: &Path) -> Option<PathBuf> {
    let app = place.join(layout().name);
    let own = fs::symlink_metadata(&app).is_ok_and(|kind| kind.is_dir());
    (own && app.join(layout().build).is_file()).then_some(app)
}

/// Put the installed app on `build`, whose CLI asset is `cli`. `None` without an app, and on every
/// channel but `blood`, which alone has it.
pub(super) fn follow(env: &UpdateEnv<'_>, cli: &Asset, build: &Build) -> Option<Desktop> {
    let app = env.desktop.as_deref()?;
    // A rollback may go to a build from before the channel, with the app of that time.
    if build.channel() != Channel::Blood && !holds(&app.with_file_name(PREVIOUS), build) {
        return None;
    }
    if holds(app, build) {
        return Some(Desktop::Current);
    }
    Some(match replace(env, cli, build, app) {
        Ok(()) => Desktop::Updated,
        Err(err) => Desktop::Failed(err.to_string()),
    })
}

fn holds(app: &Path, build: &Build) -> bool {
    fs::read_to_string(app.join(layout().build)).is_ok_and(|text| text.trim_end() == build.tag())
}

/// The app that was replaced last, beside the present one. `phux update
/// --rollback` brings it back with the CLI, without a network. It does not
/// end in `.app`, so macOS never opens it.
const PREVIOUS: &str = ".phux-blood-previous";

fn replace(env: &UpdateEnv<'_>, cli: &Asset, build: &Build, app: &Path) -> Result<(), UpdateError> {
    let place = app.parent().unwrap_or(app);
    // Beside the app, so that the renames stay on one filesystem.
    let staging = Staging::create(place)?;
    let kept = place.join(PREVIOUS);
    let fresh = if holds(&kept, build) {
        kept.clone()
    } else {
        download(env, cli, build, &staging)?
    };
    swap(app, &fresh, &kept, staging.path())
        .map_err(|err| UpdateError::Install(format!("could not replace the app: {err}")))
}

/// Put `fresh` in the place of `app`, and `app` in that of `kept`.
fn swap(app: &Path, fresh: &Path, kept: &Path, staging: &Path) -> std::io::Result<()> {
    let aside = staging.join("replaced");
    fs::rename(app, &aside)?;
    if let Err(err) = fs::rename(fresh, app) {
        fs::rename(&aside, app)?;
        return Err(err);
    }
    if kept.exists() {
        fs::remove_dir_all(kept)?;
    }
    fs::rename(&aside, kept)
}

fn download(
    env: &UpdateEnv<'_>,
    cli: &Asset,
    build: &Build,
    staging: &Staging,
) -> Result<PathBuf, UpdateError> {
    let asset = server_bundle::beside(cli, "phux-desktop-");
    let fresh = server_bundle::unpack(
        env.releases,
        env.release_keys,
        &asset,
        staging.path(),
        layout().name,
    )?;
    if !fresh.join(layout().program).is_file() || !holds(&fresh, build) {
        return Err(UpdateError::Archive(format!(
            "{} is not Phux Blood of {}",
            asset.name,
            build.tag()
        )));
    }
    // Tests have no app that Apple knows.
    if cfg!(all(target_os = "macos", not(test))) {
        runs_here(&fresh)?;
        notarized(&fresh)?;
    }
    Ok(fresh)
}

/// Whether this macOS is new enough for the app.
fn runs_here(app: &Path) -> Result<(), UpdateError> {
    let info = app.join("Contents/Info.plist");
    let needs = said(
        std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "LSMinimumSystemVersion", "raw", "-o", "-"])
            .arg(info),
    )?;
    let has = said(std::process::Command::new("/usr/bin/sw_vers").arg("-productVersion"))?;
    new_enough(&has, &needs)
}

fn said(command: &mut std::process::Command) -> Result<String, UpdateError> {
    let output = command.output();
    output
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .ok_or_else(|| UpdateError::Install("could not read which macOS the app needs".to_owned()))
}

pub(super) fn new_enough(has: &str, needs: &str) -> Result<(), UpdateError> {
    let parts = |version: &str| {
        let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());
        let mut next = || parts.next().unwrap_or(Some(0));
        Some((next()?, next()?, next()?))
    };
    match (parts(has), parts(needs)) {
        (Some(have), Some(need)) if have >= need => Ok(()),
        _ => Err(UpdateError::Install(format!(
            "it needs macOS {needs} or newer; this Mac has {has}"
        ))),
    }
}

/// Whether macOS would open it: sealed, ours, and signed with a certificate from Apple.
fn notarized(app: &Path) -> Result<(), UpdateError> {
    let said = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg("-R=identifier \"sh.phux.blood\" and anchor apple generic")
        .arg("--check-notarization")
        .arg(app)
        .output()
        .map_err(|err| UpdateError::Signature(format!("could not run codesign: {err}")))?;
    if said.status.success() {
        return Ok(());
    }
    Err(UpdateError::Signature(format!(
        "macOS does not accept the app: {}",
        String::from_utf8_lossy(&said.stderr).trim()
    )))
}
