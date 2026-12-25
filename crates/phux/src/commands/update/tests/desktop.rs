//! Phux Blood, when it is installed, follows the CLI.
use super::*;
use crate::commands::update::desktop::{self, Desktop};
use crate::commands::update::{apply, server_bundle};

type Tested = Result<(), Box<dyn std::error::Error>>;

const APP: &str = if cfg!(target_os = "macos") {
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
fn seed_app(place: &Path, marker: &str, build: &str) -> std::io::Result<PathBuf> {
    let app = place.join(APP);
    for (file, text) in [(PROGRAM, marker), (BUILD, build)] {
        let path = app.join(file);
        fs::create_dir_all(path.parent().unwrap_or(&app))?;
        fs::write(path, format!("{text}\n"))?;
    }
    Ok(app)
}

/// Serve an app beside `cli` that says it is `build`, signed with `seed`.
fn publish_app(
    fake: &mut FakeReleases,
    workdir: &Path,
    cli: &Asset,
    build: &str,
    seed: u8,
) -> Tested {
    let asset = server_bundle::beside(cli, "phux-desktop-");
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

fn program(app: &Path) -> std::io::Result<String> {
    fs::read_to_string(app.join(PROGRAM))
}

#[test]
fn an_installed_app_is_replaced_by_the_one_of_the_same_commit() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let place = scratch.path().join("apps");
    let app = seed_app(&place, "old", "blood.before")?;
    let mut fake = FakeReleases::new("v0.13.0");
    let cli = publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{NEXT_SHA}");
    publish_app(&mut fake, scratch.path(), &cli, &tag, RELEASE_SEED)?;

    let checked = update(
        &fake,
        &bin,
        Some(app.clone()),
        &UpdateOpts {
            check: true,
            ..to_blood()
        },
    )?;
    assert_eq!((checked.desktop, program(&app)?.as_str()), (None, "old\n"));

    let outcome = update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert_eq!(outcome.desktop, Some(Desktop::Updated));
    assert_eq!(outcome.document()["desktop"]["result"], "updated");
    assert_eq!(program(&app)?, "new\n");
    // Beside it stays only the one it replaced.
    assert_eq!(fs::read_dir(&place)?.count(), 2);

    // The next run finds it current and downloads no app again.
    let before = fake.downloads.borrow().len();
    let again = update(&fake, &bin, Some(app), &to_blood())?;
    assert_eq!(again.desktop, Some(Desktop::Current));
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
    // The build that a rollback restores is the one these tests were built as.
    let before = crate::commands::update::own_build()?.tag();
    let app = seed_app(&scratch.path().join("apps"), "old", &before)?;
    let mut fake = FakeReleases::new("v0.13.0");
    let cli = publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{NEXT_SHA}");
    publish_app(&mut fake, scratch.path(), &cli, &tag, RELEASE_SEED)?;
    update(&fake, &bin, Some(app.clone()), &to_blood())?;
    assert_eq!(program(&app)?, "new\n");

    let offline = FakeReleases::new("v0.13.0");
    let back = UpdateOpts {
        rollback: true,
        ..opts()
    };
    let outcome = update(&offline, &bin, Some(app.clone()), &back)?;
    assert_eq!(outcome.action, Action::RolledBack);
    assert_eq!(outcome.desktop, Some(Desktop::Updated));
    assert_eq!(fs::read_to_string(bin.join("phux"))?, "old phux");
    assert_eq!(program(&app)?, "old\n");
    assert!(offline.downloads.borrow().is_empty());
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
    let cli = publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
    let tag = format!("blood.{NEXT_SHA}");
    publish_app(&mut fake, scratch.path(), &cli, &tag, RELEASE_SEED)?;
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
        let (cli, tag, opts) = if channel == Channel::Next {
            let cli = publish_commit(&mut fake, scratch.path(), channel, NEXT_SHA);
            let next = UpdateOpts {
                channel: Some(ChannelArg::Next),
                ..opts()
            };
            (cli, format!("next.{NEXT_SHA}"), next)
        } else {
            let cli = publish(&mut fake, scratch.path(), "v9.9.9");
            (cli, "v9.9.9".to_owned(), opts())
        };
        publish_app(&mut fake, scratch.path(), &cli, &tag, RELEASE_SEED)?;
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
    let tag = format!("blood.{NEXT_SHA}");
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
        let cli = publish_commit(&mut fake, scratch.path(), Channel::Blood, NEXT_SHA);
        if let Some((build, seed)) = published {
            publish_app(&mut fake, scratch.path(), &cli, build, seed)?;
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
