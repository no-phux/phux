//! Parsing what the CLI says during onboarding.

use super::*;

#[test]
fn shims_name_only_the_agents_now_launching_in_phux() {
    let out = br#"{"schema":"phux.agent-shims/v1","action":"install","agents":[
        {"agent":"claude","state":"reinstalled"},
        {"agent":"codex","state":"installed"},
        {"agent":"opencode","state":"skipped","reason":"not on PATH"}]}"#;
    assert_eq!(parse_shims(out).unwrap(), ["claude", "codex"]);
    assert!(parse_shims(b"usage: phux agent").is_err());
}

#[test]
fn bringing_your_setup_is_skipped_without_an_agent() {
    assert_eq!(Step::Agents.next(false), Some(Step::Machines));
    assert_eq!(Step::Machines.back(false), Some(Step::Agents));
    assert_eq!(Step::Agents.next(true), Some(Step::Migrate));
    assert_eq!(Step::Machines.back(true), Some(Step::Migrate));
    assert_eq!(Step::Machines.next(true), Some(Step::Done));
    assert_eq!(Step::Welcome.back(true), None);
    assert_eq!(Step::Done.next(true), None);
    for step in Step::ALL {
        assert_eq!(Step::from_id(step.id()), Some(step));
    }
    assert_eq!(Step::from_id("gone"), None);
}

#[test]
fn skills_read_per_agent_and_tolerate_shapes() {
    let status = br#"[
        {"agent":"claude","detected":true,
         "skill":{"path":"/h/.claude/skills/phux/SKILL.md","state":"installed"},
         "hook":{"state":"installed"},"extra":1},
        {"agent":"codex","detected":true,"skill":{"state":"missing"},
         "hook":{"state":"skipped","reason":"codex has no hooks"}},
        {"agent":"opencode","detected":false,"skill":{"state":"missing"}},
        {"detected":true}
    ]"#;
    let skills = parse_skills(status).unwrap();
    assert_eq!(skills.len(), 3, "a row without an agent is dropped");
    assert!(skills[0].installed());
    assert!(!skills[1].installed());
    assert_eq!(skills[0].label(), "Installed");
    assert_eq!(skills[1].label(), "Not installed");
    assert_eq!(
        skills[1].hook_detail().as_deref(),
        Some("Hook: codex has no hooks")
    );
    assert_eq!(skills[0].hook_detail().as_deref(), Some("Hook: installed"));
    let stale = AgentSkill {
        skill: Some("stale".into()),
        ..AgentSkill::default()
    };
    assert_eq!(stale.label(), "Needs update");
    assert_eq!(stale.hook_detail(), None);
    assert_eq!(migrators(&skills), ["claude", "codex"]);
    let wrapped = br#"{"agents":[{"agent":"claude","skill":{"state":"updated"}}]}"#;
    let skills = parse_skills(wrapped).unwrap();
    assert!(skills[0].installed() && !skills[0].detected);
    assert!(
        migrators(&skills).is_empty(),
        "undetected agents migrate nothing"
    );
    assert!(parse_skills(b"usage: phux skill").is_err());
}

#[test]
fn permissions_count_what_is_granted() {
    let status = br#"{"responsible_path":"/Apps/phux Server.app","services":[
        {"service":"full_disk_access","status":"granted"},
        {"service":"screen_recording","status":"denied"},
        {"service":"accessibility","status":"not_determined"},
        {"service":"camera","status":"granted"}]}"#;
    let perms = parse_permissions(status).unwrap();
    assert_eq!(perms.granted(), 1);
    assert_eq!(perms.grant(Service::ScreenRecording), Grant::Denied);
    assert_eq!(perms.grant(Service::Accessibility), Grant::NotDetermined);
    assert_eq!(
        perms.responsible_path.as_deref(),
        Some("/Apps/phux Server.app")
    );
    let shipped = br#"{"executable":"/x/phux","responsible_path":"/Apps/phux Server.app",
        "bundle":"/S/Current/phux Server.app",
        "permissions":[{"service":"screen_recording","status":"granted"}]}"#;
    let perms = parse_permissions(shipped).unwrap();
    assert_eq!(perms.grant(Service::ScreenRecording), Grant::Granted);
    assert_eq!(
        perms.responsible_path.as_deref(),
        Some("/Apps/phux Server.app"),
        "what the server is charged to, not what is installed"
    );
    assert_eq!(perms.bundle.as_deref(), Some("/S/Current/phux Server.app"));
    assert_eq!(perms.executable.as_deref(), Some("/x/phux"));
    let bare = br#"[{"service":"accessibility","status":"granted"}]"#;
    let perms = parse_permissions(bare).unwrap();
    assert_eq!(perms.granted(), 1);
    assert_eq!(perms.grant(Service::FullDiskAccess), Grant::Unknown);
    assert_eq!(perms.responsible_path, None);
}

#[test]
fn the_next_permission_and_who_asks_for_it() {
    let perms = parse_permissions(
        br#"{"responsible_path":"/Applications/Phux Rune.app","permissions":[
        {"service":"full_disk_access","status":"granted"},
        {"service":"screen_recording","status":"not_determined"},
        {"service":"accessibility","status":"denied"}]}"#,
    )
    .unwrap();
    assert_eq!(perms.missing(), Some(Service::ScreenRecording));
    let all = Permissions {
        services: Service::ALL.map(|s| (s, Grant::Granted)).to_vec(),
        ..Permissions::default()
    };
    assert_eq!(all.missing(), None);

    let rune = Path::new("/Applications/Phux Rune.app/Contents/MacOS/phux-rune");
    assert!(perms.prompts_here(Service::ScreenRecording, rune));
    assert!(
        !perms.prompts_here(Service::Accessibility, rune),
        "asked once already: Settings"
    );
    assert!(
        !perms.prompts_here(Service::FullDiskAccess, rune),
        "no prompt exists"
    );
    let other = Path::new("/Applications/Other.app/Contents/MacOS/other");
    assert!(
        !perms.prompts_here(Service::ScreenRecording, other),
        "the prompt would name the wrong app"
    );
    let bare = Permissions {
        responsible_path: Some("/usr/local/bin".into()),
        ..perms
    };
    assert!(!bare.prompts_here(Service::ScreenRecording, Path::new("/usr/local/bin/x")));
}

#[test]
fn the_opened_bundle_comes_from_json_or_the_last_path() {
    assert_eq!(
        parse_opened(b"Opening Full Disk Access\n/Apps/phux Server.app\n").as_deref(),
        Some("/Apps/phux Server.app")
    );
    assert_eq!(
        parse_opened(br#"{"bundle_path":"/B.app"}"#).as_deref(),
        Some("/B.app")
    );
    assert_eq!(parse_opened(b"opened\n"), None);
    assert_eq!(parse_opened(b""), None);
}

#[test]
fn a_migration_names_where_its_agent_runs() {
    let out = br#"{"sources":["tmux",{"name":"ghostty","path":"/x"}],"agent":"claude",
        "config_path":"/h/.config/phux/config.kdl",
        "launched":{"session":"migrate","pane":"@12"},"prompt_bytes":4096}"#;
    let m = parse_migration(out).unwrap();
    assert_eq!(m.agent.as_deref(), Some("claude"));
    assert_eq!(m.session.as_deref(), Some("migrate"));
    assert_eq!(m.pane, Some(12));
    assert_eq!(m.sources, ["tmux", "ghostty"]);
    let numeric = parse_migration(br#"{"launched":{"pane":7}}"#).unwrap();
    assert_eq!((numeric.pane, numeric.session), (Some(7), None));
    let none = parse_migration(br#"{"launched":null}"#).unwrap();
    assert_eq!(none, Migration::default());
}

#[test]
fn an_old_cli_reads_as_unsupported() {
    assert!(unsupported(
        "`phux skill setup --json` failed: error: unrecognized subcommand 'setup'"
    ));
    assert!(unsupported("error: unexpected argument '--json' found"));
    assert!(!unsupported("permission denied"));
    assert!(!unsupported(
        r#"{"error":{"message":"claude is not installed"}}"#
    ));
}

#[test]
fn a_session_is_named_after_the_folder() {
    let taken = vec!["james".to_owned()];
    assert_eq!(session_name(Path::new("/Users/me"), &[]), "me");
    assert_eq!(session_name(Path::new("/Users/james"), &taken), "james-2");
    assert_eq!(session_name(Path::new("/home/a b@c"), &[]), "a-b-c");
    assert_eq!(session_name(Path::new("/"), &[]), "home");
}

#[test]
fn only_a_computer_with_permissions_promises_them() {
    for permissions in [true, false] {
        let p = promise(permissions);
        for words in [p.welcome, p.agents_title, p.agents_lead, p.get_started] {
            let promises = words.contains("permission") || words.contains("access");
            assert_eq!(promises, permissions, "{words}");
        }
    }
}

#[test]
fn the_last_step_starts_agents_found_here_through_the_login_shell() {
    let skill = |agent: &str, detected| AgentSkill {
        agent: agent.to_owned(),
        detected,
        ..AgentSkill::default()
    };
    let found = [
        skill("pi", true),
        skill("codex", false),
        skill("claude", true),
    ];
    assert_eq!(starters(&found), ["claude", "pi"], "tile order, found only");
    let argv = agent_argv("echo started");
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .env("SHELL", "/bin/sh")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("started"));
}

const SERVER: &str = "/U/Library/Application Support/sh.phux/Server/Versions";

/// What `phux server permissions --json` says for a server at `exe`, charged
/// to `charged`, with phux Server installed or not, and each service's
/// `(status, at_start)`.
fn report(exe: &str, charged: &str, installed: bool, rows: [(&str, &str); 3]) -> Permissions {
    let bundle = if installed {
        format!("\"{SERVER}/Current/phux Server.app\"")
    } else {
        "null".to_owned()
    };
    let rows: Vec<String> = Service::ALL
        .iter()
        .zip(rows)
        .map(|(service, (status, at_start))| {
            format!(
                r#"{{"service":"{}","status":"{status}","at_start":"{at_start}"}}"#,
                service.id()
            )
        })
        .collect();
    let json = format!(
        r#"{{"executable":"{exe}","responsible_path":"{charged}","bundle":{bundle},
            "permissions":[{}]}}"#,
        rows.join(",")
    );
    parse_permissions(json.as_bytes()).unwrap_or_default()
}

const NONE: [(&str, &str); 3] = [("denied", "denied"); 3];

#[test]
fn the_move_into_the_app_is_only_for_a_server_outside_an_installed_one() {
    let app = format!("{SERVER}/v1.2.3/phux Server.app");
    let inside = format!("{app}/Contents/MacOS/phux");
    // Installed, and running from a bare file: move.
    let outside = report(
        "/opt/homebrew/bin/phux",
        "/opt/homebrew/bin/phux",
        true,
        NONE,
    );
    assert!(outside.needs_move());
    assert_eq!(
        outside.target().as_deref(),
        Some(Path::new("/opt/homebrew/bin/phux")),
        "until it moves, the file it runs from is what gets the access"
    );
    // Installed and running from it, by a release or through Current.
    let moved = report(&inside, &app, true, NONE);
    assert!(!moved.needs_move());
    assert_eq!(
        moved.target(),
        Some(format!("{SERVER}/Current/phux Server.app").into()),
        "by the name that outlives an update"
    );
    let current = format!("{SERVER}/Current/phux Server.app/Contents/MacOS/phux");
    assert!(!report(&current, &app, true, NONE).needs_move());
    // Not installed: nothing to move into.
    let bare = report(
        "/opt/homebrew/bin/phux",
        "/opt/homebrew/bin/phux",
        false,
        NONE,
    );
    assert!(!bare.needs_move());
    assert_eq!(
        bare.target().as_deref(),
        Some(Path::new("/opt/homebrew/bin/phux"))
    );
    // An older server names no file: it can't tell, so it doesn't move.
    let old = Permissions {
        executable: None,
        ..outside
    };
    assert!(!old.needs_move());
}

#[test]
fn a_grant_since_the_server_started_needs_applying() {
    let rows = [
        ("granted", "granted"),
        ("granted", "denied"),
        ("denied", "denied"),
    ];
    let perms = report("/x/phux", "/x/phux", false, rows);
    assert!(!perms.stale(Service::FullDiskAccess), "had it at start");
    assert!(perms.stale(Service::ScreenRecording));
    assert!(!perms.stale(Service::Accessibility), "not granted at all");
    assert!(perms.needs_apply());
    assert_eq!(perms.progress(), "2 of 3 granted");

    let asked = [("granted", "not_determined"); 3];
    assert!(report("/x/phux", "/x/phux", false, asked).needs_apply());
    let live = report("/x/phux", "/x/phux", false, [("granted", "granted"); 3]);
    assert!(!live.needs_apply());
    assert_eq!(live.progress(), "All granted");
    // A server too old to say what it started with has nothing pending.
    let old = parse_permissions(br#"[{"service":"accessibility","status":"granted"}]"#)
        .unwrap_or_default();
    assert_eq!(old.granted(), 1);
    assert!(!old.needs_apply());
}

#[test]
fn only_an_app_is_named_without_its_extension() {
    let app = Path::new("/Apps/phux Server.app");
    let file = Path::new("/opt/homebrew/bin/phux");
    assert!(is_app(app) && !is_app(file));
    assert_eq!(target_name(app), "phux Server");
    assert_eq!(target_name(file), "phux");
}

/// One press starts a pass; each answer after it moves the pass on.
#[test]
fn a_pass_opens_each_missing_pane_in_turn_then_ends() {
    let answer = |granted: usize| {
        let mut rows = NONE;
        for row in rows.iter_mut().take(granted) {
            *row = ("granted", "denied");
        }
        report("/x/phux", "/x/phux", false, rows)
    };
    let mut pass = Pass::default();
    let mut did = Vec::new();
    for granted in [0, 0, 1, 1, 2, 3] {
        did.push(pass.next(&answer(granted), false));
    }
    assert_eq!(
        did,
        [
            Do::Open(Service::FullDiskAccess),
            Do::Wait,
            Do::Open(Service::ScreenRecording),
            Do::Wait,
            Do::Open(Service::Accessibility),
            Do::Finish,
        ]
    );
    // With nothing running, the last grant restarts the server by itself.
    assert_eq!(Pass::default().next(&answer(3), true), Do::Restart);
    assert_eq!(Pass::default().next(&answer(3), false), Do::Finish);
    let live = report("/x/phux", "/x/phux", false, [("granted", "granted"); 3]);
    assert_eq!(Pass::default().next(&live, true), Do::Finish);

    // A row's own button stops at that one.
    let mut one = Pass {
        only: Some(Service::Accessibility),
        ..Pass::default()
    };
    assert_eq!(
        one.next(&answer(0), false),
        Do::Open(Service::Accessibility)
    );
    let rows = [
        ("denied", "denied"),
        ("denied", "denied"),
        ("granted", "denied"),
    ];
    assert_eq!(
        one.next(&report("/x/phux", "/x/phux", false, rows), false),
        Do::Finish
    );
}

#[test]
fn a_pass_moves_the_server_once_and_first() {
    let outside = report(
        "/opt/homebrew/bin/phux",
        "/opt/homebrew/bin/phux",
        true,
        NONE,
    );
    let mut pass = Pass::default();
    assert_eq!(pass.next(&outside, false), Do::Move);
    assert_eq!(
        pass.next(&outside, false),
        Do::Open(Service::FullDiskAccess),
        "still outside: on with the file it runs from, never a second move"
    );
    let bare = report(
        "/opt/homebrew/bin/phux",
        "/opt/homebrew/bin/phux",
        false,
        NONE,
    );
    assert_eq!(
        Pass::default().next(&bare, false),
        Do::Open(Service::FullDiskAccess)
    );
}
