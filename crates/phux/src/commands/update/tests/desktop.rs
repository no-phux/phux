//! Phux Blood, when it is installed, follows the app that the blood channel names.
use super::*;
use crate::commands::update::desktop::{self, Desktop};
use crate::commands::update::{apply, server_bundle};

pub(super) type Tested = Result<(), Box<dyn std::error::Error>>;

pub(super) const APP: &str = if cfg!(target_os = "macos") {
    "Phux Blood.app"
} else {
    "phux-blood"
};
const PROGRAM: &str = if cfg!(target_os = "macos") {
    "Contents/MacOS/phux-blood"
} else {
    "phux-blood"
};
const BUILD: &str = if cfg!(target_os = "macos") {
    "Contents/Resources/phux-build"
} else {
    "phux-build"
};

/// An app in `place` whose program holds `marker`, and that says it is `build`.
pub(super) fn seed_app(place: &Path, marker: &str, build: &str) -> std::io::Result<PathBuf> {
    let app = place.join(APP);
    for (file, text) in [(PROGRAM, marker), (BUILD, build)] {
        let path = app.join(file);
        fs::create_dir_all(path.parent().unwrap_or(&app))?;
        fs::write(path, format!("{text}\n"))?;
    }
    Ok(app)
}

/// The commit of the published app: not the CLI's.
const APP_SHA: &str = "dddddddddddddddddddddddddddddddddddddddd";

/// Name the app of `APP_SHA` in `channel`'s manifest, and serve one there that says it is `build`,
/// signed with `seed`.
fn publish_app(
    fake: &mut FakeReleases,
    workdir: &Path,
    channel: Channel,
    build: &str,
    seed: u8,
) -> Tested {
    name_app(fake, channel)?;
    let cli = shared::asset(
        Product::Phux,
        &Build::Commit(channel, APP_SHA.to_owned()),
        target(),
    );
    let asset = server_bundle::beside(&cli, "phux-desktop-");
    let source = workdir.join("desktop");
    seed_app(&source.join(&asset.stem), "new", build)?;
    let archive = workdir.join(&asset.name);
    apply::tar(&[
        "-czf",
        &archive.to_string_lossy(),
        "-C",
        &source.to_string_lossy(),
        &asset.stem,
    ])?;
    let digest = apply::sha256_file(&archive)?;
    fake.serve(&asset.url, fs::read(&archive)?);
    let sidecar = format!("{digest}  {}\n", asset.name);
    sign(fake, &asset, &sidecar, &TestKey::new(seed));
    Ok(())
}

fn name_app(fake: &mut FakeReleases, channel: Channel) -> Tested {
    let named = fake
        .manifests
        .get_mut(channel.as_str())
        .ok_or("no manifest")?;
    let mut document: serde_json::Value = serde_json::from_str(named)?;
    document["products"]["phux-blood"] = serde_json::json!({"version": "9.9.9", "sha": APP_SHA});
    *named = document.to_string();
    Ok(())
}

fn update(
    fake: &FakeReleases,
    bin: &Path,
    app: Option<PathBuf>,
    opts: &UpdateOpts,
) -> Result<Outcome, UpdateError> {
    let handoff = || Handoff::Skipped;
    let release_key = TestKey::new(RELEASE_SEED).public();
    let env = UpdateEnv {
        releases: fake,
        handoff: &handoff,
        progress: &crate::commands::update::progress::silent,
        install: direct(&bin.join("phux")),
        release_keys: &[&release_key],
        server_bundle: None,
        desktop: app,
    };
    execute(opts, &env)
}

fn to_blood() -> UpdateOpts {
    UpdateOpts {
        channel: Some(ChannelArg::Blood),
        ..opts()
    }
}

/// Say that the app was built that many seconds after 1970.
fn built_at(app: &Path, seconds: u64) -> std::io::Result<()> {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    fs::File::options()
        .append(true)
        .open(app.join(BUILD))?
        .set_modified(at)
}

pub(super) fn program(app: &Path) -> std::io::Result<String> {
    fs::read_to_string(app.join(PROGRAM))
}

#[test]
fn an_installed_app_is_replaced_by_the_one_that_the_channel_names() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "blood.before")?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{APP_SHA}");
    publish_app(
        &mut fake,
        scratch.path(),
        Channel::Blood,
        &tag,
        RELEASE_SEED,
    )?;

    let checked = update(
        &fake,
        &bin,
        Some(app.clone()),
        &UpdateOpts {
            check: true,
            ..to_blood()
        },
    )?;
    let said = &checked.document()["desktop"];
    assert_eq!(said["result"], "available");
    assert_eq!(said["detail"], APP_SHA[..7]);
    assert_eq!(program(&app)?, "old\n");

    let outcome = update(&fake, &bin, Some(app.clone()), &to_blood())?;
    let moved = format!(
        "desktop:  Phux Blood updated from before to {}; quit it and open it again",
        &APP_SHA[..7]
    );
    assert_eq!(outcome.lines().last(), Some(&moved));
    assert_eq!(outcome.document()["desktop"]["result"], "updated");
    assert_eq!(program(&app)?, "new\n");
    // Beside it stays only the one it replaced.
    assert_eq!(fs::read_dir(&place)?.count(), 2);

    // The next run finds it current and downloads no app again.
    let before = fake.downloads.borrow().len();
    let again = update(&fake, &bin, Some(app), &to_blood())?;
    let current = format!("desktop:  Phux Blood is current ({})", &APP_SHA[..7]);
    assert_eq!(again.lines().last(), Some(&current));
    let later = fake.downloads.borrow();
    assert!(
        !later[before..]
            .iter()
            .any(|url| url.contains("phux-desktop"))
    );
    Ok(())
}

#[test]
fn a_rollback_brings_back_the_app_and_the_cli_without_a_network() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "blood.before")?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{APP_SHA}");
    publish_app(
        &mut fake,
        scratch.path(),
        Channel::Blood,
        &tag,
        RELEASE_SEED,
    )?;
    // Older than the one that takes its place, now and after the rollback.
    built_at(&app, 1)?;
    update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert_eq!(program(&app)?, "new\n");
    // The rollback is run by the CLI that was installed. Here it is this one, which never changes.
    let under = place.join(".phux-blood-previous/phux");
    assert_eq!(fs::read_to_string(&under)?, format!("blood.{NEXT_SHA}"));
    let own = crate::commands::update::own_build()?.tag();
    fs::write(&under, &own)?;

    let offline = FakeReleases::new("v0.13.0");
    let back = UpdateOpts {
        rollback: true,
        ..opts()
    };
    let outcome = update(&offline, &bin, Some(app.clone()), &back)?;
    assert_eq!(outcome.action, Action::RolledBack);
    assert_eq!(outcome.desktop, Some(Desktop::WentBack));
    assert_eq!(fs::read_to_string(bin.join("phux"))?, "old phux");
    assert_eq!(program(&app)?, "old\n");
    assert!(offline.downloads.borrow().is_empty());
    // And on to the newer one again.
    let onward = update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert!(matches!(onward.desktop, Some(Desktop::Updated { .. })));
    assert_eq!(program(&app)?, "new\n");
    Ok(())
}

/// The app is published after the CLI, and not with each one.
#[test]
fn a_rollback_goes_back_to_the_app_from_before_the_cli_or_leaves_it() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "blood.before")?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    // The CLI alone.
    update(&fake, &bin, Some(app.clone()), &to_blood())?;

    // Two apps, one after the other, under the same CLI.
    let kept = place.join(".phux-blood-previous");
    let tag = format!("blood.{APP_SHA}");
    publish_app(
        &mut fake,
        scratch.path(),
        Channel::Blood,
        &tag,
        RELEASE_SEED,
    )?;
    update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert_eq!(program(&kept.join("app"))?, "old\n");
    fs::write(app.join(BUILD), "blood.between\n")?;
    fs::write(app.join(PROGRAM), "between\n")?;
    built_at(&app, 1)?;
    update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert_eq!(program(&app)?, "new\n");
    assert_eq!(program(&kept.join("app"))?, "old\n");

    // The kept one was replaced under another CLI than the one that goes away now.
    let back = UpdateOpts {
        rollback: true,
        ..opts()
    };
    let outcome = update(&fake, &bin, Some(app.clone()), &back)?;
    assert_eq!(
        (outcome.action, outcome.desktop),
        (Action::RolledBack, None)
    );
    assert_eq!(program(&app)?, "new\n");
    Ok(())
}

/// The app was taken back: the CLI is updated as ever, and the installed app is left alone.
#[test]
fn an_app_that_the_channel_has_no_more_stays_and_that_is_said() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "blood.before")?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let look = UpdateOpts {
        check: true,
        ..to_blood()
    };
    for (opts, action) in [(look, Action::Checked), (to_blood(), Action::Installed)] {
        let outcome = update(&fake, &bin, Some(app.clone()), &opts)?;
        assert_eq!(
            (outcome.action, &outcome.desktop),
            (action, &Some(Desktop::NotOffered))
        );
        let said: Vec<_> = outcome
            .lines()
            .into_iter()
            .filter(|line| line.contains("Phux Blood"))
            .collect();
        assert_eq!(
            said,
            ["desktop:  the blood channel has no Phux Blood now; yours stays as it is"]
        );
    }
    assert_eq!(program(&app)?, "old\n");
    assert_eq!(fs::read_dir(&place)?.count(), 1);
    // Who has no app hears nothing of it.
    let without = update(&fake, &bin, None, &to_blood())?;
    assert_eq!(without.desktop, None);
    Ok(())
}

#[test]
fn nothing_is_installed_or_touched_without_phux_blood() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    // The Rust app, under its names on macOS and Linux.
    for name in ["Phux.app", "phux-rune"] {
        fs::create_dir_all(place.join(name))?;
        fs::write(place.join(name).join("file"), "rust")?;
    }
    assert_eq!(desktop::find(&place), None);
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{APP_SHA}");
    publish_app(
        &mut fake,
        scratch.path(),
        Channel::Blood,
        &tag,
        RELEASE_SEED,
    )?;
    let outcome = update(&fake, &bin, desktop::find(&place), &to_blood())?;
    assert_eq!((outcome.action, outcome.desktop), (Action::Installed, None));
    assert!(
        !fake
            .downloads
            .borrow()
            .iter()
            .any(|url| url.contains("phux-desktop"))
    );
    assert_eq!(fs::read_dir(&place)?.count(), 2);
    for name in ["Phux.app", "phux-rune"] {
        assert_eq!(fs::read_to_string(place.join(name).join("file"))?, "rust");
    }
    Ok(())
}

/// Even if a release there had such a file.
#[test]
fn stable_and_next_never_look_at_an_installed_app() -> Tested {
    for channel in [Channel::Stable, Channel::Next] {
        let scratch = tempfile::tempdir()?;
        let bin = seed_bin(scratch.path());
        let app = seed_app(&scratch.path().join("apps"), "old", "blood.before")?;
        let mut fake = FakeReleases::new("v0.13.0");
        let opts = if channel == Channel::Next {
            publish_commit(&mut fake, scratch.path(), channel, NEXT_SHA);
            UpdateOpts {
                channel: Some(ChannelArg::Next),
                ..opts()
            }
        } else {
            publish(&mut fake, scratch.path(), "v9.9.9");
            opts()
        };
        name_app(&mut fake, channel)?;
        let outcome = update(&fake, &bin, Some(app.clone()), &opts)?;
        assert_eq!(
            (outcome.action, &outcome.desktop),
            (Action::Installed, &None)
        );
        assert!(!outcome.lines().iter().any(|line| line.contains("Blood")));
        assert!(
            !fake
                .downloads
                .borrow()
                .iter()
                .any(|url| url.contains("phux-desktop"))
        );
        assert_eq!(program(&app)?, "old\n");
    }
    Ok(())
}

#[test]
fn an_app_is_kept_when_the_new_one_is_missing_unsigned_or_of_another_build() -> Tested {
    let tag = format!("blood.{APP_SHA}");
    let cases = [
        (None, "404"),
        (Some((tag.as_str(), 9)), "sign"),
        (Some(("blood.other", RELEASE_SEED)), "is not Phux Blood of"),
    ];
    for (published, why) in cases {
        let scratch = tempfile::tempdir()?;
        let bin = seed_bin(scratch.path());
        let app = seed_app(&scratch.path().join("apps"), "old", "blood.before")?;
        let mut fake = FakeReleases::new("v0.13.0");
        publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
        if let Some((build, seed)) = published {
            publish_app(&mut fake, scratch.path(), Channel::Blood, build, seed)?;
        } else {
            name_app(&mut fake, Channel::Blood)?;
        }
        let outcome = update(&fake, &bin, Some(app.clone()), &to_blood())?;
        // The CLI is updated all the same, and the report says what was not.
        assert_eq!(outcome.action, Action::Installed);
        let Some(Desktop::Failed(said)) = &outcome.desktop else {
            return Err(format!("{why}: {:?}", outcome.desktop).into());
        };
        assert!(said.contains(why), "{why}: {said}");
        assert!(outcome.lines().iter().any(|line| line.contains(said)));
        assert_eq!(program(&app)?, "old\n");
    }
    Ok(())
}

#[test]
fn an_app_is_kept_when_the_new_one_is_cut_short_or_changed_on_the_way() -> Tested {
    let hurt: [fn(&mut Vec<u8>); 3] = [
        |body| body.truncate(body.len() / 2),
        Vec::clear,
        |body| body.push(0),
    ];
    for hurt in hurt {
        let scratch = tempfile::tempdir()?;
        let bin = seed_bin(scratch.path());
        let place = scratch.path().join("apps");
        let app = seed_app(&place, "old", "blood.before")?;
        let mut fake = FakeReleases::new("v0.13.0");
        publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
        let tag = format!("blood.{APP_SHA}");
        publish_app(
            &mut fake,
            scratch.path(),
            Channel::Blood,
            &tag,
            RELEASE_SEED,
        )?;
        let archive = format!("phux-desktop-{tag}-{}.tar.gz", target());
        let mut body = fs::read(scratch.path().join(&archive))?;
        hurt(&mut body);
        let url = format!("https://github.com/no-phux/phux/releases/download/blood/{archive}");
        fake.serve(&url, body);
        let outcome = update(&fake, &bin, Some(app.clone()), &to_blood())?;
        let Some(Desktop::Failed(said)) = &outcome.desktop else {
            return Err(format!("{:?}", outcome.desktop).into());
        };
        assert!(said.contains("checksum mismatch"), "{said}");
        assert_eq!(program(&app)?, "old\n");
        assert_eq!(
            fs::read_dir(&place)?.count(),
            1,
            "nothing is left beside it"
        );
    }
    Ok(())
}

/// The release key signed it once, but it is not what a person should get back to by `phux update`.
#[test]
fn an_app_is_kept_when_the_channel_names_an_older_one() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let app = seed_app(&scratch.path().join("apps"), "newest", "blood.newest")?;
    built_at(&app, 4_000_000_000)?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{APP_SHA}");
    publish_app(
        &mut fake,
        scratch.path(),
        Channel::Blood,
        &tag,
        RELEASE_SEED,
    )?;
    let outcome = update(&fake, &bin, Some(app.clone()), &to_blood())?;
    let Some(Desktop::Failed(said)) = &outcome.desktop else {
        return Err(format!("{:?}", outcome.desktop).into());
    };
    assert!(said.contains("older"), "{said}");
    assert_eq!(program(&app)?, "newest\n");
    Ok(())
}

/// The CLI goes back to a version that the person names, and the app stays: it is not on that channel.
#[test]
fn an_older_version_that_is_asked_for_is_installed_and_the_app_stays() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let app = seed_app(&scratch.path().join("apps"), "newest", "blood.newest")?;
    let mut fake = FakeReleases::new("v0.13.0");
    publish(&mut fake, scratch.path(), "v0.0.1");
    let pinned = UpdateOpts {
        tag: Some("v0.0.1".to_owned()),
        channel: Some(ChannelArg::Stable),
        ..opts()
    };
    let outcome = update(&fake, &bin, Some(app.clone()), &pinned)?;
    assert_eq!((outcome.action, outcome.desktop), (Action::Installed, None));
    assert_ne!(fs::read_to_string(bin.join("phux"))?, "old phux");
    assert_eq!(program(&app)?, "newest\n");
    Ok(())
}

#[test]
fn an_app_is_found_only_where_it_names_its_build() -> Tested {
    let scratch = tempfile::tempdir()?;
    assert_eq!(desktop::find(scratch.path()), None);
    let app = seed_app(scratch.path(), "app", "blood.x")?;
    assert_eq!(desktop::find(scratch.path()), Some(app.clone()));
    let elsewhere = tempfile::tempdir()?;
    std::os::unix::fs::symlink(&app, elsewhere.path().join(APP))?;
    assert_eq!(desktop::find(elsewhere.path()), None);
    fs::remove_file(app.join(BUILD))?;
    assert_eq!(desktop::find(scratch.path()), None);
    Ok(())
}

/// A test has a `HOME` of its own, and the app in `/Applications` is still the person's.
#[test]
#[cfg(target_os = "macos")]
fn a_home_that_is_not_the_accounts_reaches_no_shared_app() {
    let (account, other) = (Path::new("/Users/p"), Path::new("/tmp/h"));
    let shared = Path::new("/Applications").to_path_buf();
    let places = |home| desktop::usual_places(Some(home), Some(account));
    assert_eq!(places(account), [shared, account.join("Applications")]);
    assert_eq!(places(other), [other.join("Applications")]);
    let unknown = desktop::usual_places(Some(other), None);
    assert_eq!(unknown, [other.join("Applications")]);
}

#[test]
fn an_app_that_is_left_alone_is_named_with_the_way_to_take_it_over() {
    let left = Desktop::LeftAlone(PathBuf::from("/Applications"));
    let line = left.line();
    assert!(line.contains("Phux Blood in /Applications"), "{line}");
    assert!(line.contains("--applications-dir /Applications"), "{line}");
    let said = serde_json::json!({"result": "left_alone", "detail": "/Applications"});
    assert_eq!(left.document(), said);
}

/// `--applications-dir` puts it anywhere.
#[test]
fn an_app_is_found_where_the_installer_noted_that_it_put_it() -> Tested {
    let scratch = tempfile::tempdir()?;
    let (bin, place) = (scratch.path().join("bin"), scratch.path().join("my apps"));
    fs::create_dir_all(&bin)?;
    let app = seed_app(&place, "app", "blood.x")?;
    let usual = desktop::places(None);
    assert_eq!(desktop::places(Some(&bin)), usual);
    let note = bin.join(".phux-blood-app");
    fs::write(&note, format!("{}\n", place.display()))?;
    assert_eq!(desktop::installed(Some(&bin)), Some(app.clone()));
    let installer = include_str!("../../../../../../scripts/install.sh");
    assert!(installer.contains("/.phux-blood-app\""));
    // Once it is removed, the app of another install is not taken for it.
    fs::remove_dir_all(&app)?;
    assert_eq!(desktop::places(Some(&bin)), [place]);
    assert_eq!(desktop::installed(Some(&bin)), None);
    // A note that is no place says nothing.
    fs::write(&note, "my apps\n")?;
    assert_eq!(desktop::places(Some(&bin)), usual);
    Ok(())
}

#[test]
fn the_installer_asks_apple_what_the_update_asks() {
    let installer = include_str!("../../../../../../scripts/install.sh");
    let rule = format!("'-R={}' --check-notarization", desktop::REQUIREMENT);
    assert_eq!(installer.matches(&rule).count(), 1);
}

#[test]
fn an_app_for_a_newer_macos_is_refused() {
    use crate::commands::update::desktop::new_enough;
    for (has, needs) in [
        ("14.4", "14.4"),
        ("14.10", "14.4"),
        ("15", "14.4"),
        ("26.1.2", "14.4.0"),
    ] {
        assert!(new_enough(has, needs).is_ok(), "{has} for {needs}");
    }
    for (has, needs) in [
        ("14.3.1", "14.4"),
        ("14", "14.4"),
        ("", "14.4"),
        ("15.0", ""),
    ] {
        assert!(new_enough(has, needs).is_err(), "{has} for {needs}");
    }
    let why = new_enough("14.2", "14.4").unwrap_err().to_string();
    assert!(
        why.contains("it needs macOS 14.4 or newer; this Mac has 14.2"),
        "{why}"
    );
}
