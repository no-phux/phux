#[test]
fn spawn_app_takes_a_name_an_optional_browser_url_and_headless() {
    let app = |line: &str| {
        let cli = crate::parse_cli(line.split_whitespace()).expect("parses");
        let Some(crate::commands::Command::Spawn(crate::commands::SpawnArgs {
            app,
            browser,
            headless,
            ..
        })) = cli.command
        else {
            panic!("expected Spawn");
        };
        (app, browser, headless)
    };
    assert_eq!(
        app("phux spawn --app TextEdit"),
        (Some("TextEdit".into()), None, false)
    );
    assert_eq!(
        app("phux spawn --app chrome --browser --headless"),
        (Some("chrome".into()), Some("about:blank".into()), true)
    );
    assert_eq!(
        app("phux spawn --app chrome --browser=https://phux.sh"),
        (Some("chrome".into()), Some("https://phux.sh".into()), false)
    );
    assert!(crate::parse_cli(["phux", "spawn", "--browser"]).is_err());
    assert!(crate::parse_cli(["phux", "spawn", "--app", "x", "--satellite", "h"]).is_ok());
}

#[test]
fn retain_and_key_flags_parse_before_the_command() {
    let cli = crate::parse_cli(
        "phux spawn --retain=30 --idempotency-key 0123456789abcdef0123456789abcdef -- true"
            .split_whitespace(),
    )
    .expect("parses");
    let Some(crate::commands::Command::Spawn(crate::commands::SpawnArgs {
        retain,
        idempotency_key,
        command,
        ..
    })) = cli.command
    else {
        panic!("expected Spawn");
    };
    assert_eq!(
        retain.map(crate::commands::duration::DurationArg::secs_i64),
        Some(30)
    );
    assert_eq!(
        idempotency_key.as_deref(),
        Some("0123456789abcdef0123456789abcdef")
    );
    assert_eq!(command, vec!["true".to_owned()]);

    let bare = crate::parse_cli(["phux", "spawn", "--retain", "--", "true"]).expect("parses");
    let Some(crate::commands::Command::Spawn(crate::commands::SpawnArgs { retain, .. })) =
        bare.command
    else {
        panic!("expected Spawn");
    };
    assert_eq!(
        retain.map(crate::commands::duration::DurationArg::secs_i64),
        Some(0),
        "bare --retain asks for the server default"
    );
    for placed in ["--target=@1", "--session=api"] {
        crate::parse_cli(["phux", "spawn", placed, "--retain", "--", "true"])
            .unwrap_or_else(|e| panic!("{placed} takes --retain: {e:?}"));
    }
}
