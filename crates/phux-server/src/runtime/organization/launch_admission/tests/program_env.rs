//! A resumed command keeps its listed environment and leaves the pane's shell.

use super::*;

fn resumed(state: &SharedState, launch: &phux_core::TerminalLaunch) -> phux_core::TerminalLaunch {
    state.with(|server| match terminal_recipe(server, launch).unwrap() {
        LaunchSpec::Terminal(launch) => launch,
        other => panic!("{other:?}"),
    })
}

#[test]
fn a_resume_sets_only_listed_variables_and_its_shell_follows_the_program() {
    hermetic_environment();
    let state = SharedState::new();
    state.with_mut(|server| {
        server.config_mut().restore.program_resume = true;
        server.config_mut().restore.trust = vec![phux_config::RestoreTrust {
            command: "nvim".into(),
        }];
        server.config_mut().shell = "/bin/sh".into();
        server.config_mut().login_shell = true;
        server.config_mut().native_host_executable = Some("/opt/phux/bin/phux".into());
    });
    let mut record = resume_record(true, Some("/"), false);
    record.env = vec![
        ("CLAUDE_CONFIG_DIR".into(), "/tmp/x".into()),
        // A store edit cannot add a variable the config does not name.
        ("LD_PRELOAD".into(), "/tmp/evil.so".into()),
    ];
    let launch = phux_core::TerminalLaunch {
        program_resume: Some(Box::new(record)),
        ..Default::default()
    };
    let admitted = resumed(&state, &launch);
    assert_eq!(admitted.argv, ["nvim", "-S", "/tmp/session.vim"]);
    assert_eq!(
        admitted.env,
        [("CLAUDE_CONFIG_DIR".to_owned(), "/tmp/x".to_owned())]
    );

    let command = state
        .with(|server| crate::runtime::apps::terminal::launch::spec_command(server, &admitted));
    let argv: Vec<_> = command
        .get_argv()
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        argv,
        [
            "/opt/phux/bin/phux",
            "resume-then-shell",
            "2",
            "/bin/sh",
            "-l",
            "nvim",
            "-S",
            "/tmp/session.vim"
        ],
        "the program runs as argv; the pane's shell takes over when it exits"
    );
    assert_eq!(
        command.get_env("CLAUDE_CONFIG_DIR"),
        Some(std::ffi::OsStr::new("/tmp/x"))
    );
    assert_eq!(command.get_env("LD_PRELOAD"), None);
    assert_eq!(
        command.get_cwd().map(|cwd| cwd.to_str().unwrap()),
        Some("/")
    );

    assert!(
        resumed(&state, &admitted).argv.is_empty(),
        "after a resume was tried, the next restart is the shell"
    );
    let plain = phux_core::TerminalLaunch::default();
    let shell =
        state.with(|server| crate::runtime::apps::terminal::launch::spec_command(server, &plain));
    assert_eq!(shell.get_argv()[0], "/bin/sh", "only a resume is wrapped");
}
