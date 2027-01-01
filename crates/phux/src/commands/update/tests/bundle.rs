//! `phux Server.app` follows the CLI on every channel, so one privacy
//! identity survives updates and rollbacks.
use phux_config::server_bundle::{APP_NAME, current_executable};

use super::*;
use crate::commands::update::{apply, server_bundle};

type Tested = Result<(), Box<dyn std::error::Error>>;

/// Pack and serve the signed bundle beside `cli`; its binary holds the
/// asset's stem.
fn publish_server(
    fake: &mut FakeReleases,
    workdir: &Path,
    cli: &Asset,
) -> Result<Asset, Box<dyn std::error::Error>> {
    let server = server_bundle::asset_beside(cli);
    let source = workdir.join("server");
    let macos = source
        .join(&server.stem)
        .join(APP_NAME)
        .join("Contents/MacOS");
    fs::create_dir_all(&macos)?;
    fs::write(macos.join("phux"), &server.stem)?;
    let archive = workdir.join(&server.name);
    apply::tar(&[
        "-czf",
        &archive.to_string_lossy(),
        "-C",
        &source.to_string_lossy(),
        &server.stem,
    ])?;
    let digest = apply::sha256_file(&archive)?;
    fake.serve(&server.url, fs::read(&archive)?);
    let sidecar = format!("{digest}  {}\n", server.name);
    sign(fake, &server, &sidecar, &TestKey::new(RELEASE_SEED));
    Ok(server)
}

fn to_next() -> UpdateOpts {
    UpdateOpts {
        channel: Some(ChannelArg::Next),
        ..opts()
    }
}

#[test]
fn a_next_update_installs_the_bundle_before_the_server_is_handed_off() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let root = scratch.path().join("Server");
    let mut fake = FakeReleases::new("v0.13.0");
    let cli = publish_next(&mut fake, scratch.path(), NEXT_SHA);
    let server = publish_server(&mut fake, scratch.path(), &cli)?;

    // The handoff re-execs the server through `Current`, so the bundle must
    // already be there when it runs.
    let bundled_at_handoff = std::cell::Cell::new(false);
    let handoff = |which| {
        bundled_at_handoff.set(current_executable(&root).is_file());
        asked(which, &Handoff::Upgrading)
    };
    let release_key = TestKey::new(RELEASE_SEED).public();
    let env = UpdateEnv {
        releases: &fake,
        handoff: &handoff,
        progress: &crate::commands::update::progress::silent,
        install: direct(&bin.join("phux")),
        installed: own_build()?,
        release_keys: &[&release_key],
        server_bundle: Some(root.clone()),
        desktop: None,
    };
    let opts = UpdateOpts {
        no_restart: false,
        ..to_next()
    };
    let outcome = execute(&opts, &env)?;

    assert_eq!(outcome.action, Action::Installed);
    assert!(
        bundled_at_handoff.get(),
        "the handoff ran before the bundle"
    );
    assert_eq!(
        fs::read_link(root.join("Versions/Current"))?,
        Path::new(&format!("next.{NEXT_SHA}"))
    );
    assert_eq!(fs::read_to_string(current_executable(&root))?, server.stem);
    Ok(())
}

#[test]
fn a_release_without_a_bundle_still_installs_the_cli() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let root = scratch.path().join("Server");
    let mut fake = FakeReleases::new("v0.13.0");
    publish_next(&mut fake, scratch.path(), NEXT_SHA);
    let outcome = run_with_bundle(
        &fake,
        direct(&bin.join("phux")),
        Handoff::Skipped,
        &UpdateOpts {
            json: true,
            ..to_next()
        },
        Some(root.clone()),
    )?;
    assert_eq!(outcome.action, Action::Installed);
    assert_eq!(
        fs::read_to_string(bin.join("phux"))?,
        format!("phux {NEXT_SHA}")
    );
    assert!(!root.join("Versions").exists());
    Ok(())
}

#[test]
fn rolling_back_to_a_next_build_points_current_at_its_kept_bundle() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let root = scratch.path().join("Server");
    let kept = format!("next.{NEXT_SHA}");
    for release in [kept.as_str(), "v9.9.9"] {
        fs::create_dir_all(root.join("Versions").join(release).join(APP_NAME))?;
    }
    std::os::unix::fs::symlink("v9.9.9", root.join("Versions/Current"))?;
    let backup = bin.join(BACKUP_DIR);
    fs::create_dir(&backup)?;
    fs::write(backup.join("phux"), "next")?;
    let manifest = serde_json::json!({"schema_version":1,"binaries":["phux"],"channel":"next","version":"0.9.0","sha":NEXT_SHA});
    fs::write(backup.join("manifest.json"), manifest.to_string())?;
    let outcome = run_with_bundle(
        &FakeReleases::new("v9.9.9"),
        direct(&bin.join("phux")),
        Handoff::Skipped,
        &UpdateOpts {
            rollback: true,
            ..opts()
        },
        Some(root.clone()),
    )?;
    assert_eq!(outcome.action, Action::RolledBack);
    assert_eq!(
        fs::read_link(root.join("Versions/Current"))?,
        Path::new(&kept)
    );
    assert!(root.join("Versions/v9.9.9").is_dir(), "nothing is pruned");
    Ok(())
}
