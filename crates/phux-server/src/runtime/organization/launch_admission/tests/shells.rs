//! A pane started as another interactive shell.

use super::*;

#[test]
fn another_listed_interactive_shell_restores_as_itself_and_commands_stay_refused() {
    let shells = "# comment\n/bin/zsh\n/opt/homebrew/bin/fish\n";
    let argv = |words: &[&str]| {
        words
            .iter()
            .map(|&word| word.to_owned())
            .collect::<Vec<_>>()
    };
    for admitted in [
        argv(&["fish"]),
        argv(&["/opt/homebrew/bin/fish", "--login"]),
        argv(&["zsh", "-l", "-i"]),
    ] {
        assert!(
            super::super::listed_shell(&admitted, shells),
            "{admitted:?}"
        );
    }
    for refused in [
        argv(&["fish", "-c", "rm -rf ~"]),
        argv(&["python"]),
        argv(&["/tmp/fish"]),
        argv(&["bin/zsh"]),
        argv(&["#"]),
        Vec::new(),
    ] {
        assert!(!super::super::listed_shell(&refused, shells), "{refused:?}");
    }

    hermetic_environment();
    let state = SharedState::new();
    state.with_mut(|s| s.config_mut().shell = "different-current-shell".into());
    let refused = phux_core::TerminalLaunch {
        argv: argv(&["python"]),
        ..Default::default()
    };
    assert!(admit(&state, &refused).is_err(), "a program is not a shell");
    let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let Some(shell) = listed
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with('/'))
    else {
        return;
    };
    let launch = phux_core::TerminalLaunch {
        argv: argv(&[shell, "-l"]),
        cwd: Some("/".into()),
        env: vec![("LD_PRELOAD".into(), "/archived/code".into())],
        ..Default::default()
    };
    state.with(|s| {
        let LaunchSpec::Terminal(admitted) = terminal_recipe(s, &launch).unwrap() else {
            panic!("terminal");
        };
        assert_eq!(admitted.argv, [shell, "-l"]);
        assert!(admitted.env.is_empty(), "the saved environment is dropped");
        assert_eq!(admitted.cwd.as_deref(), Some(std::path::Path::new("/")));
    });
    let mut command = launch;
    command.argv.extend(argv(&["-c", "rm -rf ~"]));
    assert!(
        admit(&state, &command).is_err(),
        "a shell command stays refused"
    );
}
