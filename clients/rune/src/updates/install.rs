//! Staging a verified update beside the app. A helper started at staging
//! waits for this process to exit, however it exits, and only then swaps the
//! bundle in, so quitting installs and a restart is a quit plus a flag.
//! Linux replaces the files in place when staging ends, not at exit: the
//! running binary keeps its inode, and the next launch is the new version.
//!
//! Clients refuse older versions, so a build that dies at launch can't be
//! rolled back from the feed. Before anything is swapped the new binary has to
//! draw one headless frame on this computer's GPU.

use std::fs::{self, File};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use phux_client_runtime::release::API_ASSET_ACCEPT;
use phux_client_runtime::release::signature::{RELEASE_KEYS, signed_digest};
use sha2::{Digest, Sha256};

use super::{APP, CURL, EXECUTABLE, FORMER_APP, Release, api_url, fetch};
use crate::diag;

// ponytail: no detached update helper on Windows yet (no Windows release to
// install either); `process_group` is a no-op there until the updater ports.
#[cfg(not(unix))]
trait CommandExt {
    fn process_group(&mut self, _: i32) -> &mut Self;
}
#[cfg(not(unix))]
impl CommandExt for Command {
    fn process_group(&mut self, _: i32) -> &mut Self {
        self
    }
}

const STAGING: &str = ".phux-rune-update";
const LOCK: &str = ".phux-rune-update.lock";
/// In staging: reopen after the swap. Its text is the session to reopen.
const RELAUNCH: &str = "relaunch";
/// In staging: don't swap at exit, a server update must come first.
const HOLD: &str = "hold";
const IDENTIFIER: &str = "sh.phux.rune";
/// Far above any real archive, so a hostile feed can't fill the disk.
const MAX_ARCHIVE: &str = "1073741824";
/// Far above a real launch check, which takes a second or two.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    Downloading(u8),
    Verifying,
}

fn staging(install: &Path) -> Result<PathBuf, String> {
    let parent = if cfg!(target_os = "macos") {
        install.parent().ok_or("The app has no parent directory.")?
    } else {
        install
    };
    Ok(parent.join(STAGING))
}

fn lock_file(staging: &Path) -> PathBuf {
    staging.with_file_name(LOCK)
}

fn failed(what: &str, error: impl std::fmt::Display) -> String {
    format!("{what}: {error}")
}

/// Require that a release key signed exactly the digest the feed publishes.
/// The feed is unsigned, so its digest alone would let a host that rewrites
/// release assets vouch for any archive.
fn check_signed(
    release: &Release,
    keys: &[&str],
    fetch: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let url = release.url();
    let sidecar = fetch(&format!("{url}.sha256"))
        .map_err(|error| failed("Could not download the checksum", error))?;
    let minisig = fetch(&format!("{url}.sha256.minisig")).map_err(|error| {
        failed(
            "No signature could be downloaded; nothing was installed",
            error,
        )
    })?;
    let signed = signed_digest(&sidecar, &minisig, &release.archive(), keys)
        .map_err(|error| error.to_string())?;
    if signed == release.sha256 {
        Ok(())
    } else {
        Err("The update feed and the signed checksum disagree; nothing was installed.".to_owned())
    }
}

fn check_digest(path: &Path, expected: &str) -> Result<(), String> {
    let mut file =
        File::open(path).map_err(|error| failed("Could not read the download", error))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| failed("Could not read the download", error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = crate::num::hex(&hasher.finalize());
    if digest == expected {
        Ok(())
    } else {
        Err("The download does not match its signed checksum; nothing was installed.".to_owned())
    }
}

/// The release archive into `to`, through GitHub's API when
/// `releases/download` will not serve it.
fn download(release: &Release, to: &Path, report: &dyn Fn(Progress)) -> Result<(), String> {
    let url = release.url();
    let first = match transfer(&url, None, release.size, to, report) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    let Some(api) = api_url(&url) else {
        return Err(first);
    };
    transfer(&api, Some(API_ASSET_ACCEPT), release.size, to, report).map_err(|_| first)
}

/// Reports the file's real size against the published `size` as curl writes it.
fn transfer(
    url: &str,
    accept: Option<&str>,
    size: u64,
    to: &Path,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    let mut command = Command::new(CURL);
    command
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--connect-timeout",
            "10",
            "--retry",
            "2",
        ])
        .args(["--max-time", "900", "--max-filesize", MAX_ARCHIVE]);
    if let Some(accept) = accept {
        command.args(["-H", accept]);
    }
    let mut child = command
        .arg("-o")
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed("Could not start curl", error))?;
    let mut shown = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => return Err(failed("Waiting for curl", error)),
        }
        let bytes = fs::metadata(to).map_or(0, |meta| meta.len());
        let percent = (bytes.saturating_mul(100) / size).min(100) as u8;
        if shown != Some(percent) {
            shown = Some(percent);
            report(Progress::Downloading(percent));
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut message = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut message);
    }
    Err(failed("The download failed", message.trim()))
}

fn run(command: &mut Command, what: &str) -> Result<String, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| failed(what, error))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(failed(what, String::from_utf8_lossy(&output.stderr).trim()))
    }
}

/// Have `binary` draw a frame, away from any server and this user's settings.
fn launch_check(binary: &Path, dir: &Path, timeout: Duration) -> Result<(), String> {
    let frame = dir.join("launch-check.png");
    let mut child = Command::new(binary)
        .arg("--socket")
        .arg(dir.join("no-server"))
        .arg("--snap")
        .arg(&frame)
        .args(["--at", "0.2", "--size", "640x360"])
        .env("RUNE_PREFS_DIR", dir.join("launch-check-prefs"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed("The update does not run on this computer", error))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The update never finished starting; nothing was installed.".to_owned());
            }
            Err(error) => return Err(failed("Waiting for the update to start", error)),
        }
    };
    let drew = fs::metadata(&frame).is_ok_and(|meta| meta.len() > 0);
    if status.success() && drew {
        Ok(())
    } else {
        Err("The update does not start on this computer; nothing was installed.".to_owned())
    }
}

fn plist(app: &Path, key: &str) -> Result<String, String> {
    run(
        Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", &format!("Print :{key}")])
            .arg(app.join("Contents/Info.plist")),
        "The update has no Info.plist",
    )
}

fn unpacked_app(unpacked: &Path) -> Option<PathBuf> {
    [APP, FORMER_APP]
        .map(|name| unpacked.join(name))
        .into_iter()
        .find(|app| app.is_dir())
}

/// The app inside `archive`, verified, at `<staging>/Phux.app`. The archive
/// names it either way; see `FORMER_APP`.
fn stage_macos(archive: &Path, dir: &Path, release: &Release) -> Result<(), String> {
    let unpacked = dir.join("unpacked");
    run(
        Command::new("/usr/bin/ditto")
            .arg("-x")
            .arg("-k")
            .arg(archive)
            .arg(&unpacked),
        "Could not unpack the update",
    )?;
    let app = unpacked_app(&unpacked).ok_or("The archive holds no app.")?;
    run(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&app),
        "The update's signature does not verify",
    )?;
    let names_itself = plist(&app, "CFBundleIdentifier")? == IDENTIFIER;
    if !names_itself || plist(&app, "CFBundleShortVersionString")? != release.version {
        return Err("The archive is not the release that was checked.".to_owned());
    }
    launch_check(
        &app.join("Contents/MacOS").join(EXECUTABLE),
        dir,
        LAUNCH_TIMEOUT,
    )?;
    fs::rename(&app, dir.join(APP)).map_err(|error| failed("Could not stage the update", error))?;
    fs::remove_dir_all(&unpacked).map_err(|error| failed("Could not stage the update", error))?;
    fs::remove_file(archive).map_err(|error| failed("Could not stage the update", error))
}

/// Everything in the archive beside the binary, so notices and the menu entry
/// keep up with it.
fn adopt_files(member: &Path, install: &Path) -> Result<(), String> {
    let adopted = |error| failed("Could not install the update", error);
    for file in fs::read_dir(member).map_err(adopted)? {
        let file = file.map_err(adopted)?;
        if file.file_name() != EXECUTABLE {
            fs::rename(file.path(), install.join(file.file_name())).map_err(adopted)?;
        }
    }
    Ok(())
}

/// Swap the files now, the binary last: one rename each, on the same volume.
fn install_linux(
    archive: &Path,
    dir: &Path,
    install: &Path,
    release: &Release,
) -> Result<(), String> {
    run(
        Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(dir),
        "Could not unpack the update",
    )?;
    let member = archive
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".tar.gz"))
        .ok_or("The archive has an unexpected name.")?;
    let member = dir.join(member);
    let binary = member.join(EXECUTABLE);
    let reported = run(
        Command::new(&binary).arg("--version"),
        "The update does not run on this computer",
    )?;
    if !reported.ends_with(&release.version) {
        return Err("The archive is not the release that was checked.".to_owned());
    }
    launch_check(&binary, dir, LAUNCH_TIMEOUT)?;
    adopt_files(&member, install)?;
    fs::rename(&binary, install.join(EXECUTABLE))
        .map_err(|error| failed("Could not install the update", error))?;
    let _ = fs::remove_dir_all(dir);
    Ok(())
}

/// Download, verify, and make ready. Nothing outside the staging directory
/// changes before every check has passed.
pub(crate) fn stage(
    install: &Path,
    release: &Release,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    let result = stage_verified(install, release, report);
    diag::note(diag::UPDATES, &outcome(install, &release.version, &result));
    result
}

fn outcome(install: &Path, version: &str, result: &Result<(), String>) -> String {
    match result {
        Err(error) => format!("update to {version} failed: {error}"),
        Ok(()) if cfg!(target_os = "macos") => {
            format!("staged {version} for {}", install.display())
        }
        Ok(()) => format!("installed {version} at {}", install.display()),
    }
}

fn stage_verified(
    install: &Path,
    release: &Release,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    check_signed(release, RELEASE_KEYS, fetch)?;
    let dir = staging(install)?;
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|error| failed("Could not write beside the app", error))?;
    let result = stage_in(install, &dir, release, report);
    if result.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    result
}

fn stage_in(
    install: &Path,
    dir: &Path,
    release: &Release,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    let archive = dir.join(release.archive());
    download(release, &archive, report)?;
    report(Progress::Verifying);
    check_digest(&archive, &release.sha256)?;
    if cfg!(target_os = "macos") {
        stage_macos(&archive, dir, release)?;
        swap_after_exit(
            install,
            &dir.join(APP),
            Path::new("/usr/bin/open"),
            std::process::id(),
        )
    } else {
        install_linux(&archive, dir, install, release)
    }
}

/// Every path arrives as a positional parameter, never as script text.
const RUNNING: &str = r#"running() {
  /bin/ps -axww -o command= | PHUX_EXE="$1/Contents/MacOS/phux-rune" /usr/bin/awk \
    'index($0, ENVIRON["PHUX_EXE"]) == 1 { found = 1 } END { exit !found }'
}
"#;

const WAIT: &str = r#"pid=$1; lock=$2; staged=$3; installed=$4; opener=$5; swap=$6
while kill -0 "$pid" 2>/dev/null; do sleep 1; done
exec /usr/bin/lockf -s -t 30 "$lock" /bin/sh -c "$swap" phux-swap "$staged" "$installed" "$opener""#;

const SWAP: &str = r#"staged=$1; installed=$2; opener=$3
staging=${staged%/*}
previous="$staging/previous.app"
if [ ! -d "$staged" ]; then
  echo "no staged update at $staged; nothing changed"
  exit 1
fi
if [ -f "$staging/hold" ] && [ ! -f "$staging/relaunch" ]; then
  echo "a server update comes first; this app stays as it was"
  exit 0
fi
# An instance opened during the wait keeps its bundle.
if running "$installed"; then
  echo "Phux is running again; the update downloads again next time"
  exit 1
fi
relaunch=0
if [ -f "$staging/relaunch" ]; then
  relaunch=1
  session=$(cat "$staging/relaunch")
fi
# A copy under the former name lands as Phux.app, unless one is there.
target=$installed
renamed="${installed%/*}/Phux.app"
case "$installed" in
  */"Phux Rune.app") [ -e "$renamed" ] || [ -L "$renamed" ] || target=$renamed ;;
esac
if [ -e "$installed" ] && ! mv "$installed" "$previous"; then
  echo "could not move the installed app aside; nothing changed"
  exit 1
fi
if ! mv "$staged" "$target"; then
  [ ! -e "$previous" ] || mv "$previous" "$installed"
  echo "could not install the update; the previous app is restored"
  exit 1
fi
rm -rf "$staging"
/usr/bin/xattr -d com.apple.quarantine "$target" 2>/dev/null || true
echo "installed the update at $target"
[ "$relaunch" = 1 ] || exit 0
if [ -n "$session" ]; then
  exec "$opener" "$target" --args --session "$session"
fi
exec "$opener" "$target""#;

fn log() -> Stdio {
    let Some(dir) = diag::dir() else {
        return Stdio::null();
    };
    let _ = fs::create_dir_all(&dir);
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(diag::UPDATES))
        .map_or_else(|_| Stdio::null(), Stdio::from)
}

fn swap_after_exit(install: &Path, staged: &Path, opener: &Path, pid: u32) -> Result<(), String> {
    let dir = staged.parent().ok_or("The staged app has no parent.")?;
    Command::new("/bin/sh")
        .args(["-c", WAIT, "phux-update", &pid.to_string()])
        .arg(lock_file(dir))
        .arg(staged)
        .arg(install)
        .arg(opener)
        .arg(format!("{RUNNING}{SWAP}"))
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(log())
        .stderr(log())
        .spawn()
        .map_err(|error| failed("Could not start the update helper", error))?;
    Ok(())
}

/// Keep the staged app out at exit, or let it in. Linux installs at staging.
pub(crate) fn hold(install: &Path, held: bool) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let flag = staging(install)?.join(HOLD);
    let result = if held {
        fs::write(flag, "")
    } else {
        fs::remove_file(flag).or_else(|error| match error.kind() {
            std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        })
    };
    result.map_err(|error| failed("Could not hold the update", error))
}

/// Ask for the updated app to reopen on `session` once this process exits.
pub(crate) fn relaunch_after_exit(install: &Path, session: Option<&str>) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let flag = staging(install)?.join(RELAUNCH);
        return fs::write(flag, session.unwrap_or_default())
            .map_err(|error| failed("Could not ask for a restart", error));
    }
    Command::new("/bin/sh")
        .args([
            "-c",
            r#"pid=$1; shift; while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done; exec "$@""#,
            "phux-relaunch",
            &std::process::id().to_string(),
        ])
        .arg(install.join(EXECUTABLE))
        .args(
            session
                .into_iter()
                .flat_map(|session| ["--session", session]),
        )
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed("Could not restart", error))?;
    Ok(())
}

/// How many processes run this bundle's executable, this one included.
fn instances(install: &Path) -> usize {
    let exe = install.join("Contents/MacOS").join(EXECUTABLE);
    let exe = exe.to_string_lossy();
    run(
        Command::new("/bin/ps").args(["-axww", "-o", "command="]),
        "ps",
    )
    .map_or(1, |list| {
        list.lines().filter(|l| l.starts_with(&*exe)).count()
    })
}

/// A staged update whose helper never ran (a reboot took it) is discarded at
/// launch, unless a helper is swapping right now.
pub(crate) fn clear_stale(install: &Path) {
    let Ok(dir) = staging(install) else { return };
    if !dir.exists() {
        return;
    }
    if !cfg!(target_os = "macos") {
        let _ = fs::remove_dir_all(dir);
        return;
    }
    // Another copy's helper may still be waiting on it.
    if instances(install) > 1 {
        return;
    }
    let _ = Command::new("/usr/bin/lockf")
        .args(["-s", "-t", "0"])
        .arg(lock_file(&dir))
        .arg("/bin/rm")
        .arg("-rf")
        .arg(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests;
