//! Keep Phux, the desktop app, at the newest build of the channel that phux follows.
//!
//! The channel's manifest names the app's commit, which is often another one
//! than the CLI's: the app is built only when it changed, and is published
//! after the CLI (`phux-desktop-<release>-<target>.tar.gz`). Only an app that
//! is already installed is replaced. The app checks nothing itself: it runs
//! `phux update`, so the one gate is the one here. A release key signed the
//! digest, and the bytes match it. A macOS app must be notarized by Apple too.
//! A signature never expires, so an app that is older than the installed one is refused.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use phux_client_runtime::release::{self as shared, Build, Product};

use super::apply::Staging;
use super::{Channel, Plan, UpdateEnv, UpdateError, UpdateOpts, outcome, server_bundle};

mod name;
mod swap;

#[cfg(test)]
pub(super) use name::{Done, give_back, take, tidy_menu};
#[cfg(test)]
pub(super) use swap::exchange;
pub(super) use swap::put_back;
use swap::{APP, PREVIOUS, kept_under, swap};

/// Where an app says which build it is, and how its directory is named.
pub(super) struct Layout {
    /// As it is installed.
    name: &'static str,
    /// As its archive has it. On a Mac it was installed by this name too, up to 2.1.0.
    packed: &'static str,
    build: &'static str,
    program: &'static str,
    /// What holds its bundle id, on a Mac.
    info: Option<&'static str>,
}

pub(super) const MACOS: Layout = Layout {
    name: "Phux.app",
    packed: "Phux Blood.app",
    build: "Contents/Resources/phux-build",
    program: "Contents/MacOS/phux-blood",
    info: Some("Contents/Info.plist"),
};
const LINUX: Layout = Layout {
    name: "phux-blood",
    packed: "phux-blood",
    build: "phux-build",
    program: "phux-blood",
    info: None,
};

impl Layout {
    /// The app in `place`: a directory of its own that names its build, and on a Mac has our bundle id.
    pub(super) fn find(&self, place: &Path) -> Option<PathBuf> {
        let names = [self.name, self.packed].map(|name| place.join(name));
        names.into_iter().find(|app| self.is_app(app))
    }

    fn is_app(&self, app: &Path) -> bool {
        let ours = |info| name::bundle_id(&app.join(info)).as_deref() == Some(name::OURS);
        is_own_dir(app) && app.join(self.build).is_file() && self.info.is_none_or(ours)
    }
}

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
    /// Replaced; a running one is the old one until it is opened again. Both commits in short, the
    /// first when the replaced app named one.
    Updated { from: Option<String>, to: String },
    /// `--rollback`: the one before is back.
    WentBack,
    /// `--check`: a newer one is published, of this commit in short.
    Available(String),
    /// The newest there is, of this commit in short.
    Current(String),
    /// The channel has none, or has it no more. The installed one stays.
    NotOffered(Channel),
    /// One is there, in this directory, and it did not come with this CLI.
    LeftAlone(PathBuf),
    /// Left as it was.
    Failed(String),
}

impl Desktop {
    /// The `--json` record: a stable token and why it failed.
    pub(super) fn document(&self) -> serde_json::Value {
        let (result, detail) = match self {
            Self::Updated { .. } => ("updated", None),
            Self::WentBack => ("went_back", None),
            Self::Available(commit) => ("available", Some(commit.clone())),
            Self::Current(_) => ("current", None),
            Self::NotOffered(_) => ("not_offered", None),
            Self::LeftAlone(place) => ("left_alone", Some(place.display().to_string())),
            Self::Failed(why) => ("failed", Some(why.clone())),
        };
        serde_json::json!({"result": result, "detail": detail})
    }

    /// The human line.
    pub(super) fn line(&self) -> String {
        let said = match self {
            Self::Updated { from, to } => {
                let from = from
                    .as_ref()
                    .map_or_else(String::new, |from| format!("from {from} "));
                format!("Phux updated {from}to {to}; quit it and open it again")
            }
            Self::WentBack => {
                "Phux went back to the one before; quit it and open it again".to_owned()
            }
            Self::Available(commit) => format!("a newer Phux app is ready ({commit})"),
            Self::Current(commit) => format!("Phux is current ({commit})"),
            Self::NotOffered(channel) => format!(
                "the {} channel has no desktop app now; yours stays as it is",
                channel.as_str()
            ),
            Self::LeftAlone(place) => format!(
                "the app in {place} did not come with this phux and stays as it is; \
                 the installer takes it over with `--applications-dir {place}`",
                place = place.display()
            ),
            Self::Failed(why) => format!("Phux was not updated ({why})"),
        };
        format!("desktop:  {said}")
    }
}

/// Beside the CLI: the directory that the installer put the app in, which `--applications-dir` can
/// set to any.
const PLACE_FILE: &str = ".phux-blood-app";

/// The app that came with the CLI in `bin_dir`.
pub(super) fn installed(bin_dir: Option<&Path>) -> Option<PathBuf> {
    places(bin_dir).iter().find_map(|place| find(place))
}

/// Where that app can be: only where the installer noted it, for one elsewhere came with another
/// CLI. Without a note, where it goes for this user.
pub(super) fn places(bin_dir: Option<&Path>) -> Vec<PathBuf> {
    bin_dir.and_then(noted_place).map_or_else(
        || usual_places(home().as_deref(), account_home().as_deref()),
        |place| vec![place],
    )
}

/// An app where people have one that [`places`] leaves out: it was moved, or came with another CLI.
pub(super) fn left_alone(bin_dir: Option<&Path>) -> Option<Desktop> {
    let ours = places(bin_dir);
    let account = account_home();
    usual_places(account.as_deref(), account.as_deref())
        .into_iter()
        .filter(|place| !ours.contains(place))
        .find(|place| find(place).is_some())
        .map(Desktop::LeftAlone)
}

fn noted_place(bin_dir: &Path) -> Option<PathBuf> {
    let place = fs::read_to_string(bin_dir.join(PLACE_FILE)).ok()?;
    let place = PathBuf::from(place.trim_end_matches('\n'));
    place.is_absolute().then_some(place)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// The home that the system has for whoever runs this, whatever `HOME` says.
fn account_home() -> Option<PathBuf> {
    let user = nix::unistd::User::from_uid(nix::unistd::geteuid());
    user.ok().flatten().map(|user| user.dir)
}

/// `/Applications` is the account's: with another `HOME`, as a test has, it is not looked at.
pub(super) fn usual_places(home: Option<&Path>, account: Option<&Path>) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        let shared = home.is_some() && home == account;
        let shared = shared.then(|| PathBuf::from("/Applications"));
        let own = home.map(|home| home.join("Applications"));
        shared.into_iter().chain(own).collect()
    } else {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|data| data.is_absolute());
        data.or_else(|| home.map(|home| home.join(".local/share")))
            .into_iter()
            .collect()
    }
}

/// Put back an app that an update had moved aside when the power went, wherever [`installed`] looks. Then it
/// gets its name, and what was done for that is said. Not on the way back to a phux that may know another one.
pub(super) fn mend(bin_dir: Option<&Path>, opts: &UpdateOpts) -> Vec<String> {
    if opts.check || opts.dry_run {
        return Vec::new();
    }
    for place in places(bin_dir) {
        put_back(&place);
    }
    if opts.rollback {
        Vec::new()
    } else {
        named(bin_dir)
    }
}

pub(super) fn find(place: &Path) -> Option<PathBuf> {
    layout().find(place)
}

/// Give the installed app the name that it has now, and say what was done for it. A build of this repository
/// leaves the person's app alone.
pub(super) fn named(bin_dir: Option<&Path>) -> Vec<String> {
    if phux_config::instance::is_dev_build() {
        return Vec::new();
    }
    let mut done = name::Done::default();
    for place in places(bin_dir) {
        name::take(layout(), &place, &mut done);
    }
    let Some(app) = installed(bin_dir) else {
        return done.said;
    };
    if cfg!(target_os = "linux") {
        let home = home();
        for data in usual_places(home.as_deref(), home.as_deref()) {
            name::tidy_menu(&data.join("applications"), &mut done);
        }
    }
    if done.renamed {
        run_alone(Path::new(LSREGISTER), &["-f".as_ref(), app.as_os_str()]);
    }
    if done.older_went {
        // `phux://` links opened that one.
        run_alone(&app.join(layout().program), &["--open-links".as_ref()]);
    }
    done.said
}

/// After another phux was put in `bin_dir`, the app has the name that this one finds it by.
pub(super) fn name_for(env: &UpdateEnv<'_>) -> Option<String> {
    let place = env.desktop.as_deref()?.parent()?;
    name::give_back(layout(), place, &env.install.bin_dir()?.join("phux"))
}

/// Launch Services learns of the new name from this before the app is opened.
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// Nobody waits for it, and nothing depends on it.
fn run_alone(program: &Path, args: &[&std::ffi::OsStr]) {
    use std::process::{Command, Stdio};
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let _ = command.spawn();
}

/// A directory, and no link to one.
fn is_own_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|kind| kind.is_dir())
}

/// The channel's manifest was read, and names no app for the installed one to follow. Whoever asks for a
/// version by its number moves the CLI alone.
const fn has_no_offer(env: &UpdateEnv<'_>, plan: &Plan) -> bool {
    env.desktop.is_some() && !plan.pinned && plan.latest.is_some() && plan.app.is_none()
}

/// A build's tag as [`Desktop`] names it: a version, or the start of a commit.
fn in_short(tag: &str) -> Option<String> {
    let tag = tag.trim();
    if let Some(version) = tag.strip_prefix('v') {
        return Some(version.to_owned());
    }
    let (_, commit) = tag.split_once('.')?;
    Some(commit.chars().take(7).collect())
}

fn short(build: &Build) -> String {
    in_short(&build.tag()).unwrap_or_default()
}

/// Whether the channel has a newer app than the installed one.
pub(super) fn check(env: &UpdateEnv<'_>, plan: &Plan) -> Option<Desktop> {
    if has_no_offer(env, plan) {
        return Some(Desktop::NotOffered(plan.channel));
    }
    let (app, build) = (env.desktop.as_deref()?, plan.app.as_ref()?);
    Some(if holds(app, build) {
        Desktop::Current(short(build))
    } else if known_order(app, plan, build) == Some(Ordering::Less) {
        Desktop::Failed(older(build).to_string())
    } else {
        Desktop::Available(short(build))
    })
}

/// Put the installed app on the channel's newest one. `None` without an app, and on a channel
/// that has none.
pub(super) fn follow(env: &UpdateEnv<'_>, plan: &Plan) -> Option<Desktop> {
    if has_no_offer(env, plan) {
        return Some(Desktop::NotOffered(plan.channel));
    }
    let (app, build) = (env.desktop.as_deref()?, plan.app.as_ref()?);
    if holds(app, build) {
        return Some(Desktop::Current(short(build)));
    }
    let from = fs::read_to_string(app.join(layout().build))
        .ok()
        .and_then(|tag| in_short(&tag));
    Some(match replace(env, plan, build, app) {
        Ok(()) => Desktop::Updated {
            from,
            to: short(build),
        },
        Err(err) => Desktop::Failed(err.to_string()),
    })
}

/// After a rollback of the CLI, bring back the app that was used with the restored one, without a
/// network. `None` when the app did not change since then.
pub(super) fn go_back(env: &UpdateEnv<'_>, plan: &Plan) -> Option<Desktop> {
    let app = env.desktop.as_deref()?;
    let place = app.parent()?;
    let kept = place.join(PREVIOUS);
    if !kept_under(&kept, &plan.installed) {
        return None;
    }
    let swapped = Staging::create(place).and_then(|staging| {
        swap(app, &kept.join(APP), &kept, &staging, &plan.target).map_err(|err| not_replaced(&err))
    });
    Some(match swapped {
        Ok(()) => Desktop::WentBack,
        Err(err) => Desktop::Failed(err.to_string()),
    })
}

fn holds(app: &Path, build: &Build) -> bool {
    fs::read_to_string(app.join(layout().build)).is_ok_and(|text| text.trim_end() == build.tag())
}

fn not_replaced(err: &std::io::Error) -> UpdateError {
    UpdateError::Install(format!("could not replace the app: {err}"))
}

fn replace(env: &UpdateEnv<'_>, plan: &Plan, build: &Build, app: &Path) -> Result<(), UpdateError> {
    let order = known_order(app, plan, build);
    if order == Some(Ordering::Less) {
        return Err(older(build));
    }
    let place = app.parent().unwrap_or(app);
    // Beside the app, so that the renames stay on one filesystem.
    let staging = Staging::create(place)?;
    let kept = place.join(PREVIOUS);
    let fresh = if holds(&kept.join(APP), build) {
        kept.join(APP)
    } else {
        download(env, plan.host_target, build, &staging)?
    };
    if order.is_none() && is_of_line(app, build) && built(&fresh) < built(app) {
        return Err(older(build));
    }
    swap(app, &fresh, &kept, &staging, &plan.target).map_err(|err| not_replaced(&err))
}

/// By the commits that this phux knows, as for the CLI itself.
fn known_order(app: &Path, plan: &Plan, build: &Build) -> Option<Ordering> {
    let present = fs::read_to_string(app.join(layout().build)).unwrap_or_default();
    let sha = present.trim_end().rsplit('.').next().unwrap_or_default();
    let ancestors = phux_config::build_name::ancestors();
    outcome::known_order(plan.installed.commit()?, ancestors, sha, build.commit()?)
}

/// Whether both are numbered releases, or both are commits. Whoever goes from one to the other wants the
/// app that is there, which can be older.
fn is_of_line(app: &Path, build: &Build) -> bool {
    let tag = fs::read_to_string(app.join(layout().build)).unwrap_or_default();
    match build {
        Build::Stable(_) => tag.starts_with('v'),
        Build::Commit(..) => tag
            .split_once('.')
            .and_then(|(name, _)| Channel::named(name))
            .is_some_and(Channel::tracks_commits),
    }
}

/// When an app was built, in seconds. The signed archive says so for the file that names the build. This
/// also finds one that is older than all the commits this phux knows.
fn built(app: &Path) -> Option<u64> {
    let at = fs::metadata(app.join(layout().build))
        .ok()?
        .modified()
        .ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

fn older(build: &Build) -> UpdateError {
    UpdateError::Downgrade(format!(
        "the channel names an older app ({}); keeping the installed one",
        build.tag()
    ))
}

fn download(
    env: &UpdateEnv<'_>,
    target: &'static str,
    build: &Build,
    staging: &Staging,
) -> Result<PathBuf, UpdateError> {
    let cli = shared::asset(Product::Phux, build, target);
    let asset = server_bundle::beside(&cli, "phux-desktop-");
    let fresh = server_bundle::unpack(
        env.releases,
        env.release_keys,
        &asset,
        staging.path(),
        layout().packed,
    )?;
    if !fresh.join(layout().program).is_file() || !holds(&fresh, build) {
        return Err(UpdateError::Archive(format!(
            "{} is not the app of {}",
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

/// Who must have signed the app. The last part is our team at Apple, as in the certificate of every Mac
/// program that we publish. If it ever changes, it changes here and in `install/src/blood-app.sh`; a test
/// holds the two together. Who has an older phux then needs the installer once.
pub(super) const REQUIREMENT: &str = r#"identifier "sh.phux.blood" and anchor apple generic and certificate leaf[subject.OU] = "AE44G4MFLU""#;

/// Whether macOS would open it: sealed, ours, and signed with a certificate from Apple.
fn notarized(app: &Path) -> Result<(), UpdateError> {
    let said = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(format!("-R={REQUIREMENT}"))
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
