//! Install the macOS `phux Server.app` every channel publishes beside the
//! CLI (`phux-server-<release>-<target>.tar.gz`) into the stable layout
//! `phux_config::server_bundle` reads: `Versions/<release>/phux Server.app`
//! plus `Versions/Current -> <release>`, keeping the previous release for
//! rollback. `<release>` is the build's tag: `vX.Y.Z`, `next.<sha>`
//! or `blood.<sha>`.
//! The same gate as the CLI applies: a release key signed the digest and
//! the bytes match it.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use phux_client_runtime::release::{self as shared, Asset, Build};
use phux_config::server_bundle::APP_NAME;
use phux_config::socket::default_socket_path;
use phux_resource::proc_query::running_programs;

use super::apply::{self, Staging};
use super::{ReleaseSource, UpdateError};
use crate::commands::own_program::{self, TimeUp};

/// The server bundle asset beside the CLI asset `cli`.
pub(crate) fn asset_beside(cli: &Asset) -> Asset {
    beside(cli, "phux-server-")
}

/// The asset published beside `cli` whose name starts with `prefix` in
/// place of `phux-`.
pub(super) fn beside(cli: &Asset, prefix: &str) -> Asset {
    let rename = |name: &str| name.replacen("phux-", prefix, 1);
    let url = cli.url.rsplit_once('/').map_or_else(
        || rename(&cli.url),
        |(base, _)| format!("{base}/{}", rename(&cli.name)),
    );
    Asset {
        stem: rename(&cli.stem),
        name: rename(&cli.name),
        url,
    }
}

/// The version directory of `build`: its tag. `None` for a commit that
/// is not 40 lowercase hex digits, so a string read from a backup or a
/// manifest is never a path component unchecked.
pub(super) fn version_dir(build: &Build) -> Option<String> {
    build
        .commit()
        .is_none_or(|sha| shared::is_lower_hex(sha, 40))
        .then(|| build.tag())
}

/// Download, verify and install the bundle for `build` under `root`.
pub(super) fn install(
    releases: &dyn ReleaseSource,
    release_keys: &[&str],
    cli: &Asset,
    build: &Build,
    root: &Path,
) -> Result<(), UpdateError> {
    let release = version_dir(build).ok_or_else(|| {
        UpdateError::Install(format!("{} names no release directory", build.tag()))
    })?;
    let asset = asset_beside(cli);
    fs::create_dir_all(root).map_err(|err| {
        UpdateError::Install(format!("could not create {}: {err}", root.display()))
    })?;
    // Under the root, so the final rename stays on one filesystem.
    let staging = Staging::create(root)?;
    let app = unpack(releases, release_keys, &asset, staging.path(), APP_NAME)?;
    if !app.join("Contents/MacOS/phux").is_file() {
        return Err(UpdateError::Archive(format!(
            "{} has no Contents/MacOS/phux",
            asset.name
        )));
    }
    let stands_in = own_program::stand_in(&default_socket_path());
    publish(root, &app, &release, stands_in)
        .map_err(|err| UpdateError::Install(format!("could not install {APP_NAME}: {err}")))
}

/// Download `asset` into `staging`, verify it, and unpack the one directory
/// `name` it holds, which may contain only directories and regular files.
pub(super) fn unpack(
    releases: &dyn ReleaseSource,
    release_keys: &[&str],
    asset: &Asset,
    staging: &Path,
    name: &str,
) -> Result<PathBuf, UpdateError> {
    let archive = staging.join(&asset.name);
    releases.download(&asset.url, &archive)?;
    let expected = super::signed_digest(releases, release_keys, asset, staging)?;
    apply::verify_digest(&archive, &expected, &asset.name)?;
    let listing = apply::tar(&["-tzf", &archive.to_string_lossy()])?;
    let prefix = format!("{}/{name}/", asset.stem);
    for member in listing.lines().map(str::trim).filter(|m| !m.is_empty()) {
        let inside = member == asset.stem
            || member == format!("{}/", asset.stem)
            || member
                .strip_prefix(&prefix)
                .is_some_and(|rest| !rest.split('/').any(|part| part == ".." || part == "."));
        if !inside {
            return Err(UpdateError::Archive(format!(
                "unexpected member `{member}` in {}",
                asset.name
            )));
        }
    }
    apply::tar(&[
        "-xzf",
        &archive.to_string_lossy(),
        "-C",
        &staging.to_string_lossy(),
    ])?;
    let app = staging.join(&asset.stem).join(name);
    refuse_links(&app)?;
    Ok(app)
}

/// A bundle from a release archive holds only directories and regular files.
fn refuse_links(dir: &Path) -> Result<(), UpdateError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| UpdateError::Archive(format!("{} is unreadable: {err}", dir.display())))?;
    for entry in entries {
        let path = entry
            .map_err(|err| UpdateError::Archive(format!("unpack directory error: {err}")))?
            .path();
        let kind = fs::symlink_metadata(&path)
            .map_err(|err| {
                UpdateError::Archive(format!("{} is unreadable: {err}", path.display()))
            })?
            .file_type();
        if kind.is_dir() {
            refuse_links(&path)?;
        } else if !kind.is_file() {
            return Err(UpdateError::Archive(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Move `app` to `root/Versions/<release>/phux Server.app`, point `Current`
/// at it, and prune every other version but the one `Current` named before and
/// those that something still runs: a 1.x server is reached only by its own
/// program, or by the one that `stands_in` for it. When nobody can tell which one
/// does, all stay until the next update.
/// A release already present is kept as it is: a running server may be
/// executing it.
fn publish(
    root: &Path,
    app: &Path,
    release: &str,
    stands_in: Result<Option<PathBuf>, TimeUp>,
) -> std::io::Result<()> {
    let version = root.join("Versions").join(release);
    if !version.join(APP_NAME).exists() {
        fs::create_dir_all(&version)?;
        fs::rename(app, version.join(APP_NAME))?;
    }
    close_to_others(&root.join("Versions"));
    close(root);
    if let Some(own) = root.parent().filter(|dir| dir.ends_with("sh.phux")) {
        close(own);
    }
    let previous = point_current(root, release)?;
    let Ok(stands_in) = stands_in else {
        return Ok(());
    };
    let mut keep = vec![
        OsStr::new("Current").to_owned(),
        OsStr::new(release).to_owned(),
    ];
    keep.extend(previous);
    let programs = running_programs().into_iter().chain(stands_in);
    keep.extend(programs.filter_map(|program| version_of(root, &program)));
    prune(root, &keep);
    Ok(())
}

/// Let nobody but the owner write in `dir` and below, whatever the umask was: the
/// server goes back to a release only then. Best effort: some may be another's.
fn close_to_others(dir: &Path) {
    close(dir);
    if fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            close_to_others(&entry.path());
        }
    }
}

/// As [`close_to_others`], of one file or folder. A link stays as it is.
fn close(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    let mode = meta.permissions().mode();
    if !meta.is_symlink() && mode & 0o022 != 0 {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode & !0o022));
    }
}

/// The entry of `root/Versions` that `program` is in.
pub(crate) fn version_of(root: &Path, program: &Path) -> Option<OsString> {
    // The system names a program without the links on the way to it.
    let versions = root.join("Versions").canonicalize().ok()?;
    let inside = program.strip_prefix(versions).ok()?;
    Some(inside.iter().next()?.to_owned())
}

/// Atomically point `root/Versions/Current` at `release`, returning what
/// it named before.
pub(crate) fn point_current(
    root: &Path,
    release: &str,
) -> std::io::Result<Option<std::ffi::OsString>> {
    let current = root.join("Versions/Current");
    let previous = fs::read_link(&current).ok().map(PathBuf::into_os_string);
    let next = root.join("Versions/.Current.next");
    let _ = fs::remove_file(&next);
    std::os::unix::fs::symlink(release, &next)?;
    // rename(2) replaces the link itself, never what it points at.
    fs::rename(&next, &current)?;
    Ok(previous)
}

/// Remove every entry of `root/Versions` not named in `keep` (which names
/// `Current` itself). Best effort:
/// what cannot be removed now is removed by the next update.
pub(crate) fn prune(root: &Path, keep: &[std::ffi::OsString]) {
    let Ok(entries) = fs::read_dir(root.join("Versions")) else {
        return;
    };
    for entry in entries.flatten() {
        if !keep.iter().any(|name| *name == entry.file_name()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client_runtime::release::Version;

    fn app_in(dir: &Path, marker: &str) -> PathBuf {
        let app = dir.join(APP_NAME);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/phux"), marker).unwrap();
        app
    }

    #[test]
    fn publishing_flips_current_and_keeps_one_previous_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Server");
        for release in ["v1.0.0", "v1.1.0", "v1.2.0"] {
            let incoming = tmp.path().join(format!("in-{release}"));
            publish(&root, &app_in(&incoming, release), release, Ok(None)).unwrap();
            assert_eq!(
                fs::read_link(root.join("Versions/Current")).unwrap(),
                Path::new(release)
            );
        }
        let mut versions: Vec<_> = fs::read_dir(root.join("Versions"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        versions.sort();
        assert_eq!(versions, ["Current", "v1.1.0", "v1.2.0"]);
        let exe = phux_config::server_bundle::current_executable(&root);
        assert_eq!(fs::read_to_string(exe).unwrap(), "v1.2.0");

        // Rolling back re-points Current; nothing is pruned that is kept.
        point_current(&root, "v1.1.0").unwrap();
        let exe = phux_config::server_bundle::current_executable(&root);
        assert_eq!(fs::read_to_string(exe).unwrap(), "v1.1.0");
    }

    #[test]
    fn nobody_else_may_write_in_a_release() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let root = home.join("sh.phux/Server");
        let versions = root.join("Versions");
        // As an earlier phux left it, with a umask that lets a group write.
        let old = versions.join("v1.0.0");
        let app = app_in(&old, "v1.0.0");
        std::os::unix::fs::symlink("v1.0.0", versions.join("Current"))?;
        let program = app.join("Contents/MacOS/phux");
        let inside = [&program, &app, &old, &versions, &root];
        let own = home.join("sh.phux");
        for path in inside.into_iter().chain([&own, &home]) {
            fs::set_permissions(path, fs::Permissions::from_mode(0o775))?;
        }
        let incoming = app_in(&tmp.path().join("in"), "v1.1.0");
        fs::set_permissions(&incoming, fs::Permissions::from_mode(0o775))?;

        publish(&root, &incoming, "v1.1.0", Ok(None))?;

        let mode = |path: &Path| fs::metadata(path).map(|is| is.permissions().mode() & 0o777);
        let new = versions.join("v1.1.0").join(APP_NAME);
        for path in inside.into_iter().chain([&own, &new]) {
            assert_eq!(mode(path)?, 0o755, "{}", path.display());
        }
        // Above phux's own folders it is the person's business.
        assert_eq!(mode(&home)?, 0o775);
        Ok(())
    }

    /// What the next test runs as a server would run: from inside a version.
    #[test]
    fn waits_for_the_end_of_its_input() {
        if std::env::var_os("PHUX_TEST_WAITS").is_some() {
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }

    #[test]
    fn a_version_that_still_runs_outlives_two_updates() {
        let tmp = tempfile::tempdir().unwrap();
        // The way to it goes over a link, as in a home on another volume.
        fs::create_dir(tmp.path().join("real")).unwrap();
        let root = tmp.path().join("Server");
        std::os::unix::fs::symlink(tmp.path().join("real"), &root).unwrap();
        let update = |release: &str| {
            let app = app_in(&tmp.path().join(release), release);
            publish(&root, &app, release, Ok(None)).unwrap();
        };
        update("v1.0.0");
        let program = root.join("Versions/v1.0.0/phux Server.app/Contents/MacOS/phux");
        fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let mut server = std::process::Command::new(&program)
            .args([
                "--exact",
                "commands::update::server_bundle::tests::waits_for_the_end_of_its_input",
            ])
            .env("PHUX_TEST_WAITS", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        update("v1.1.0");
        update("v1.2.0");
        assert!(program.is_file(), "deleted under the server that runs it");
        assert!(matches!(server.try_wait(), Ok(None)), "still running");
        drop(server.stdin.take());
        assert!(server.wait().unwrap().success());
        update("v1.3.0");
        assert!(!program.exists(), "kept for nobody");
    }

    #[test]
    fn what_stands_in_for_a_program_that_is_gone_is_kept() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?.join("Server");
        let program = root.join("Versions/v1.0.0/phux Server.app/Contents/MacOS/phux");
        for release in ["v1.0.0", "v1.1.0", "v1.2.0"] {
            let app = app_in(&tmp.path().join(release), release);
            publish(&root, &app, release, Ok(Some(program.clone())))?;
        }
        assert!(program.is_file());
        Ok(())
    }

    /// One that hangs may have been asked before the one that answers.
    #[test]
    fn nothing_goes_while_nobody_can_tell_what_stands_in() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("Server");
        let update = |release: &str, stands_in| {
            publish(
                &root,
                &app_in(&tmp.path().join(release), release),
                release,
                stands_in,
            )
        };
        update("v1.0.0", Ok(None))?;
        update("v1.1.0", Err(TimeUp::Timeout))?;
        update("v1.2.0", Err(TimeUp::Timeout))?;
        let first = root.join("Versions/v1.0.0");
        assert!(first.is_dir());
        update("v1.3.0", Ok(None))?;
        assert!(!first.exists());
        Ok(())
    }

    #[test]
    fn a_version_directory_is_the_build_tag_and_never_an_unchecked_sha() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            version_dir(&Build::Commit(shared::Channel::Next, sha.to_owned())),
            Some(format!("next.{sha}"))
        );
        assert_eq!(
            Version::parse("1.2.3").and_then(|version| version_dir(&Build::Stable(version))),
            Some("v1.2.3".to_owned())
        );
        for bad in ["../../etc", "ABCDEF", ""] {
            assert_eq!(
                version_dir(&Build::Commit(shared::Channel::Next, bad.to_owned())),
                None,
                "{bad}"
            );
        }
        let next = shared::asset(
            shared::Product::Phux,
            &Build::Commit(shared::Channel::Next, sha.to_owned()),
            "aarch64-apple-darwin",
        );
        let server = asset_beside(&next);
        assert_eq!(
            server.name,
            format!("phux-server-next.{sha}-aarch64-apple-darwin.tar.gz")
        );
        assert!(
            server.url.ends_with(&format!("/next/{}", server.name)),
            "{}",
            server.url
        );
    }

    #[test]
    fn the_server_asset_sits_beside_the_cli_asset() {
        let cli = Asset {
            stem: "phux-v1.2.3-aarch64-apple-darwin".to_owned(),
            name: "phux-v1.2.3-aarch64-apple-darwin.tar.gz".to_owned(),
            url: "https://github.com/no-phux/phux/releases/download/v1.2.3/\
                  phux-v1.2.3-aarch64-apple-darwin.tar.gz"
                .to_owned(),
        };
        let server = asset_beside(&cli);
        assert_eq!(server.stem, "phux-server-v1.2.3-aarch64-apple-darwin");
        assert_eq!(
            server.name,
            "phux-server-v1.2.3-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            server.url,
            "https://github.com/no-phux/phux/releases/download/v1.2.3/\
             phux-server-v1.2.3-aarch64-apple-darwin.tar.gz"
        );
    }
}
