//! The channel is a preference; it is not proof of which binary is installed.
use super::*;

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
    assert_eq!(super::channel::read_file(&bin), Some(built_for));
    Ok(())
}
