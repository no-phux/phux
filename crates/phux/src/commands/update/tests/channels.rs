//! The channel is a preference; it is not proof of which binary is installed.
use super::*;
use crate::commands::update::{VersionChange, outcome};

type Tested = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_check_names_the_exact_channel_and_published_build() -> Tested {
    let mut fake = FakeReleases::new("v9.9.9");
    fake.name(Channel::Next, "9.9.9", NEXT_SHA, UNUSED_DIGEST);
    let result = run(
        &fake,
        direct(Path::new("/home/ada/.local/bin/phux")),
        Handoff::Skipped,
        &UpdateOpts {
            channel: Some(ChannelArg::Next),
            ..check()
        },
    )?;
    let report = result.lines().join("\n");
    assert!(report.contains("latest:   9.9.9+next.0123456"), "{report}");
    assert!(report.contains("`phux update --channel next`"), "{report}");
    assert_eq!(result.document()["target_label"], "9.9.9+next.0123456");
    assert_eq!(
        result.document()["current_label"],
        phux_config::build_name::label()
    );
    Ok(())
}

#[test]
fn a_pin_is_not_the_latest_and_keeps_its_install_command() -> Tested {
    let fake = FakeReleases::new("v9.9.9");
    let outcome = run(
        &fake,
        direct(Path::new("/home/ada/.local/bin/phux")),
        Handoff::Skipped,
        &UpdateOpts {
            tag: Some("v0.0.1".to_owned()),
            ..check()
        },
    )?;
    let report = outcome.lines().join("\n");
    assert!(
        report.contains("--channel stable --version v0.0.1"),
        "{report}"
    );
    assert!(report.contains("downgrade"), "{report}");
    assert!(!report.contains("already on the latest"));
    Ok(())
}

#[test]
fn same_release_switch_persists_only_for_a_real_selection() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let install = direct(&bin.join("phux"));
    channel::persist(&bin, Channel::Lts)?;
    let fake = FakeReleases::new(&format!("v{}", current_version()?));
    for options in [
        check(),
        UpdateOpts {
            dry_run: true,
            ..opts()
        },
        UpdateOpts {
            no_restart: false,
            ..opts()
        },
    ] {
        let expected = if options.check || options.dry_run {
            Channel::Lts
        } else {
            Channel::Stable
        };
        let result = run(
            &fake,
            install.clone(),
            Handoff::Upgrading,
            &UpdateOpts {
                channel: Some(ChannelArg::Stable),
                ..options
            },
        )?;
        assert_eq!(channel::resolve(None, &install), expected);
        let went = &result.servers[0].went;
        let is_asked = !options.check && !options.dry_run;
        assert_eq!(went == &Handoff::Upgrading, is_asked, "{went:?}");
    }
    assert!(fake.downloads.borrow().is_empty());
    Ok(())
}

#[test]
fn rollback_restores_lts_after_installing_next() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let install = direct(&bin.join("phux"));
    channel::persist(&bin, Channel::Lts)?;
    let mut fake = FakeReleases::new("v9.9.9");
    publish_next(&mut fake, scratch.path(), NEXT_SHA);
    run(
        &fake,
        install.clone(),
        Handoff::Skipped,
        &UpdateOpts {
            channel: Some(ChannelArg::Next),
            ..opts()
        },
    )?;
    let outcome = run(
        &fake,
        install.clone(),
        Handoff::Skipped,
        &UpdateOpts {
            rollback: true,
            ..opts()
        },
    )?;
    assert_eq!(channel::resolve(None, &install), Channel::Lts);
    assert_eq!(outcome.document()["channel"], "lts");
    Ok(())
}

#[test]
fn recovery_invalidates_the_running_plan_and_read_only_checks_do_not_recover() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let install = direct(&bin.join("phux"));
    let fake = FakeReleases::new(&format!("v{}", current_version()?));
    let journal = bin.join(".phux-update-transaction");
    fs::create_dir(&journal)?;
    fs::write(journal.join("phux"), "pre-interruption")?;
    fs::write(
        journal.join("manifest.json"),
        r#"{"schema_version":1,"binaries":["phux"],"channel":"lts"}"#,
    )?;
    for options in [
        check(),
        UpdateOpts {
            dry_run: true,
            ..opts()
        },
    ] {
        run(&fake, install.clone(), Handoff::Skipped, &options)?;
        assert!(journal.exists());
    }
    let error = run(
        &fake,
        install,
        Handoff::Skipped,
        &UpdateOpts {
            channel: Some(ChannelArg::Stable),
            ..opts()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("retry"), "{error}");
    assert_eq!(fs::read(bin.join("phux"))?, b"pre-interruption");
    assert_eq!(channel::read_file(&bin), Some(Channel::Lts));
    assert!(!journal.exists());
    Ok(())
}

#[test]
fn restoring_a_commit_keeps_its_channel_package_label_and_exact_sha() -> Tested {
    let saved = serde_json::json!({"schema_version":1,"binaries":["phux"],"version":"0.9.0","sha":NEXT_SHA});
    // Backups from before the blood channel do not say what they were built for.
    restores(saved.clone(), Channel::Next)?;
    let mut blood = saved;
    blood["built_for"] = "blood".into();
    restores(blood, Channel::Blood)
}

fn restores(mut manifest: serde_json::Value, built_for: Channel) -> Tested {
    let channel = built_for.as_str();
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    let backup = bin.join(BACKUP_DIR);
    fs::create_dir(&backup)?;
    fs::write(backup.join("phux"), channel)?;
    manifest["channel"] = channel.into();
    fs::write(backup.join("manifest.json"), manifest.to_string())?;
    let fake = FakeReleases::new("v9.9.9");
    let result = run(
        &fake,
        direct(&bin.join("phux")),
        Handoff::Skipped,
        &UpdateOpts {
            rollback: true,
            ..opts()
        },
    )?;
    let label = format!("0.9.0+{channel}.0123456");
    assert_eq!(result.document()["target_label"], label.as_str());
    assert_eq!(result.document()["to"], label.as_str());
    let rolled_back = format!(
        "rolled back {} -> {label}: phux",
        result.document()["from"].as_str().unwrap_or_default()
    );
    assert_eq!(result.action_lines(), [rolled_back]);
    assert_eq!(
        result.document()["target_version"],
        format!("{channel}.{NEXT_SHA}")
    );
    // By the name that the restored phux knows.
    assert_eq!(
        fs::read_to_string(bin.join(".phux-channel"))?,
        format!("{channel}\n")
    );
    Ok(())
}

/// The last builds called blood go on to next, and never back to an older commit there.
#[test]
fn a_blood_build_goes_to_a_newer_next_and_to_no_older_one() -> Tested {
    let commit = |channel, byte: &str| Build::Commit(channel, byte.repeat(40));
    let installed = commit(Channel::Blood, "a");
    let ancestors = "b".repeat(40);
    let change = |target: &Build| outcome::classify_change(&installed, target, &ancestors);
    assert_eq!(
        change(&commit(Channel::Next, "b")),
        VersionChange::Other,
        "an older commit"
    );
    for (byte, which) in [("a", "the same commit"), ("c", "a newer commit")] {
        let target = commit(Channel::Next, byte);
        assert_eq!(change(&target), VersionChange::Upgrade, "{which}");
        let plan = plan_for(&installed, Channel::Next, "0.13.0", &byte.repeat(40), None)?;
        assert!(plan.update_available());
    }
    Ok(())
}

/// The manifest of next is there and its files are not.
#[test]
fn a_next_that_is_being_published_changes_nothing() -> Tested {
    let scratch = tempfile::tempdir()?;
    let bin = seed_bin(scratch.path());
    fs::write(bin.join(".phux-channel"), "blood\n")?;
    let before = fs::read(bin.join("phux"))?;
    let mut fake = FakeReleases::new("v9.9.9");
    fake.name(Channel::Next, "9.9.9", NEXT_SHA, UNUSED_DIGEST);
    let install = direct(&bin.join("phux"));
    let went = run(&fake, install.clone(), Handoff::Skipped, &opts());
    assert!(went.is_err(), "installed what is not there");
    assert_eq!(fs::read(bin.join("phux"))?, before);
    assert_eq!(fs::read_to_string(bin.join(".phux-channel"))?, "blood\n");
    publish_next(&mut fake, scratch.path(), NEXT_SHA);
    run(&fake, install, Handoff::Skipped, &opts())?;
    assert_eq!(fs::read_to_string(bin.join(".phux-channel"))?, "next\n");
    Ok(())
}
