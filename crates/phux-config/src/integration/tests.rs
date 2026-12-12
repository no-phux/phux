use super::*;

const CLAUDE: &str = r#"
schema_version = 1
id = "claude-code"
display_name = "Claude Code"
kind = "terminal-agent"
first_party = true
capabilities = ["terminal-control"]

[detect]
mode = "opt-in"
command = "claude"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_CLAUDE_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]
fresh_args = ["--session-id", "${PHUX_AGENT_SESSION_ID}"]
fork_args = ["--resume", "${PHUX_AGENT_SESSION_ID}", "--fork-session"]

[agent_identity]
name = "claude"
kind = "claude"

[launch]
command = ["sh", "${PHUX_PLUGIN_ROOT}/scripts/phux-agent-wrap.sh", "--name", "claude", "--kind", "claude", "--", "claude"]
required_executables = ["claude"]
working_directory = "workspace"
"#;

fn parse(text: &str) -> Result<IntegrationTemplate, IntegrationError> {
    parse_integration_template(text, Path::new("claude-code.toml"))
}

#[test]
fn acp_install_paths_and_auth_args_are_optional_and_bounded() {
    let plain = parse("id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['p', 'acp']\n").unwrap();
    let acp = plain.native.unwrap();
    assert!(acp.install_paths.is_empty() && acp.auth_args.is_empty());
    let declared = parse(
        "id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['p', 'acp']\n\
             install_paths = ['~/.p/bin/p', '/opt/p/bin/p']\nauth_args = ['auth', 'login']\n",
    )
    .unwrap();
    let acp = declared.native.unwrap();
    assert_eq!(acp.install_paths, ["~/.p/bin/p", "/opt/p/bin/p"]);
    assert_eq!(acp.auth_args, ["auth", "login"]);
    for bad in [
        "install_paths = ['relative/p']",
        "install_paths = ['']",
        "auth_args = ['']",
        "auth_args = [\"a\\u0000b\"]",
    ] {
        let text = format!("id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['p']\n{bad}\n");
        assert!(parse(&text).is_err(), "{bad}");
    }
    // Pinning needs a bare program to look up.
    assert!(
        parse("id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['/bin/p']\ninstall_paths = ['/x/p']\n")
            .is_err()
    );
}

#[test]
#[cfg(unix)]
fn pin_program_prefers_path_then_install_paths_and_rewrites_requirements() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let bin = tmp.path().join("bin");
    let installed = home.join(".p/bin/p");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(&installed, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o700)).unwrap();
    let text = "id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['p', 'acp']\n\
                    required_executables = ['p', 'git']\ninstall_paths = ['~/.p/bin/p']\n";
    let pinned = |path: &Path| {
        let mut acp = parse(text).unwrap().native.unwrap();
        acp.pin_program(Some(path.as_os_str()), Some(home.as_os_str()));
        acp.launch
    };
    let want = installed
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let launch = pinned(&bin);
    assert_eq!(launch.command, [want.as_str(), "acp"]);
    assert_eq!(launch.required_executables, [want.as_str(), "git"]);
    std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        pinned(&bin).command,
        ["p", "acp"],
        "nothing found: unchanged"
    );
    let mut unpinned = parse("id = 'p'\n[acp]\nprovider = 'p'\ncommand = ['sh']\n")
        .unwrap()
        .native
        .unwrap();
    unpinned.pin_program(Some(bin.as_os_str()), Some(home.as_os_str()));
    assert_eq!(
        unpinned.launch.command,
        ["sh"],
        "no install_paths: never pinned"
    );
}

#[test]
fn acp_is_explicit_bounded_and_independent_of_terminal_launch() {
    let template = parse("id = 'custom'\n[acp]\nprovider = 'custom'\ncommand = ['custom-acp', 'literal; argument']\n").unwrap();
    assert!(template.launch.is_none());
    let acp = template.native.unwrap();
    assert_eq!(acp.backend, NativeBackend::Acp);
    assert_eq!(acp.launch.required_executables, ["custom-acp"]);
    assert_eq!(acp.launch.command[1], "literal; argument");
    for section in [
        "[native]\nbackend = 'node'",
        "[acp]\nbackend = 'node'",
        "[acp]\nbackend = 'omp-rpc'",
    ] {
        assert!(
            parse(&format!(
                "id = 'bad'\n{section}\nprovider = 'custom'\ncommand = ['custom-acp']\n"
            ))
            .is_err()
        );
    }
    let huge = format!(
        "id = 'bad'\n[acp]\nprovider = 'custom'\ncommand = ['custom-acp', '{}']\n",
        "x".repeat(4097)
    );
    assert!(parse(&huge).is_err());
}

#[test]
fn parses_launch_and_ignores_unmodeled_keys() {
    let template = parse(CLAUDE).expect("valid template parses");
    assert_eq!(template.id, "claude-code");
    assert_eq!(template.display_name.as_deref(), Some("Claude Code"));
    assert_eq!(template.kind.as_deref(), Some("terminal-agent"));
    let session = template.session_identity.expect("session identity");
    assert!(session.supports_native_restore());
    assert!(session.supports_native_fresh());
    assert_eq!(session.native_env, "PHUX_CLAUDE_SESSION_ID");
    let launch = template.launch.expect("launch present");
    assert_eq!(launch.command[0], "sh");
    assert_eq!(launch.command.last().unwrap(), "claude");
    assert_eq!(launch.required_executables, ["claude"]);
    assert_eq!(launch.working_directory, LaunchWorkingDirectory::Workspace);
    let identity = template.agent_identity.expect("agent identity present");
    assert_eq!(identity.name.as_deref(), Some("claude"));
    assert_eq!(identity.kind.as_deref(), Some("claude"));
}

/// Optional sections default sensibly: no identity, a workspace
/// working directory, blank strings as `None`, no `[launch]` as
/// not-launchable.
#[test]
fn optional_sections_normalize() {
    let bare =
        parse("id = \"bare\"\n[launch]\ncommand = [\"sh\", \"-c\", \"true\"]\n").expect("valid");
    assert_eq!(bare.agent_identity, None);
    assert_eq!(
        bare.launch.expect("launch").working_directory,
        LaunchWorkingDirectory::Workspace
    );

    let rooted = parse(
        "id = \"x\"\n[agent_identity]\nname = \"  \"\nkind = \"\"\n\
             [launch]\ncommand = [\"sh\"]\nworking_directory = \"plugin-root\"\n",
    )
    .expect("valid");
    let identity = rooted.agent_identity.expect("section present");
    assert_eq!((identity.name, identity.kind), (None, None));
    assert_eq!(
        rooted.launch.expect("launch").working_directory,
        LaunchWorkingDirectory::PluginRoot
    );

    let detect_only = parse("id = \"detect-only\"\n").expect("valid");
    assert!(detect_only.launch.is_none());
}

/// Schema violations are errors, including a malformed
/// `[agent_identity]` (a typo must not silently drop the `--kind`
/// default it provides).
#[test]
fn malformed_templates_are_rejected() {
    for text in [
        "display_name = \"No Id\"\n[launch]\ncommand = [\"sh\"]\n",
        "id = \"empty\"\n[launch]\ncommand = []\n",
        "id = \"blank\"\n[launch]\ncommand = [\"  \", \"arg\"]\n",
    ] {
        assert!(
            matches!(parse(text), Err(IntegrationError::Invalid(_))),
            "{text}"
        );
    }
    for body in [
        "[agent_identity]\nkind = 3",
        "[agent_identity]\nkind = [\"claude\"]",
        "agent_identity = \"claude\"",
    ] {
        let text = format!("id = \"bad\"\n{body}\n[launch]\ncommand = [\"sh\"]\n");
        assert!(
            matches!(parse(&text), Err(IntegrationError::Parse { .. })),
            "{text}"
        );
    }
}

#[test]
fn launch_executable_requirements_are_optional_and_bare() {
    let without = parse(
        r#"
id = "without"
[launch]
command = ["agent"]
"#,
    )
    .expect("requirements are optional");
    assert!(without.launch.unwrap().required_executables.is_empty());

    for requirement in ["", " grok", "grok ", "bin/grok", "bin\\grok"] {
        let text = format!(
            r#"
id = "bad-requirement"
[launch]
command = ["agent"]
required_executables = [{requirement:?}]
"#
        );
        assert!(
            matches!(parse(&text), Err(IntegrationError::Invalid(_))),
            "accepted invalid executable requirement {requirement:?}"
        );
    }

    for requirements in [
        format!("{:?}", vec!["grok"; MAX_REQUIRED_EXECUTABLES + 1]),
        format!("[{:?}]", "x".repeat(MAX_EXECUTABLE_NAME_BYTES + 1)),
    ] {
        let text = format!(
            r#"
id = "oversized-requirement"
[launch]
command = ["agent"]
required_executables = {requirements}
"#
        );
        assert!(matches!(parse(&text), Err(IntegrationError::Invalid(_))));
    }
}

/// The identity is one argv element, never shell-split, with distinct
/// resume, fresh and fork arguments.
#[test]
fn native_identity_is_one_structured_argument() {
    let session = parse(CLAUDE)
        .expect("valid")
        .session_identity
        .expect("policy");
    let claude = ["claude".to_owned()];
    let hostile = "team session; printf definitely-not-shell";
    assert_eq!(
        session.resume_argv(&claude, hostile).expect("bounded"),
        ["claude", "--resume", hostile]
    );
    assert_eq!(
        session.fresh_argv(&claude, "0123-abcd").expect("fresh"),
        ["claude", "--session-id", "0123-abcd"]
    );
    assert_eq!(
        session.fork_argv(&claude, hostile).unwrap_or_default(),
        ["claude", "--resume", hostile, "--fork-session"]
    );
}

/// Forking is opt-in: a template without `fork_args` refuses, and
/// `fork_args` needs the resume policy it forks from.
#[test]
fn fork_args_are_optional_and_need_resume_args() {
    let plain = CLAUDE.replace(
        r#"fork_args = ["--resume", "${PHUX_AGENT_SESSION_ID}", "--fork-session"]"#,
        "",
    );
    let Ok(Some(session)) = parse(&plain).map(|template| template.session_identity) else {
        panic!("a template without fork_args is valid");
    };
    assert!(!session.supports_native_fork());
    assert_eq!(
        session.fork_argv(&["claude".to_owned()], "abc"),
        Err(SessionResumeError::Unsupported)
    );
    let orphan = CLAUDE
        .replace(
            r#"resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]"#,
            "",
        )
        .replace(
            r#"fresh_args = ["--session-id", "${PHUX_AGENT_SESSION_ID}"]"#,
            "",
        );
    assert!(matches!(parse(&orphan), Err(IntegrationError::Invalid(_))));
    let no_placeholder = CLAUDE.replace(
        r#"fork_args = ["--resume", "${PHUX_AGENT_SESSION_ID}", "--fork-session"]"#,
        r#"fork_args = ["--fork-session"]"#,
    );
    assert!(matches!(
        parse(&no_placeholder),
        Err(IntegrationError::Invalid(_))
    ));
}

#[test]
fn resume_policy_rejects_bad_env_and_placeholder_counts() {
    for (native_env, resume_args) in [
        ("BAD-NAME", r#"["--resume", "${PHUX_AGENT_SESSION_ID}"]"#),
        ("BASH_ENV", r#"["--resume", "${PHUX_AGENT_SESSION_ID}"]"#),
        (
            "PHUX_AGENT_ID",
            r#"["--resume", "${PHUX_AGENT_SESSION_ID}"]"#,
        ),
        ("PHUX_GOOD_SESSION_ID", r#"["--resume"]"#),
        (
            "PHUX_GOOD_SESSION_ID",
            r#"["${PHUX_AGENT_SESSION_ID}", "${PHUX_AGENT_SESSION_ID}"]"#,
        ),
        (
            "PHUX_GOOD_SESSION_ID",
            r#"["--resume=${PHUX_AGENT_SESSION_ID}"]"#,
        ),
    ] {
        let text = format!(
            r#"
id = "bad"

[session_identity]
mode = "native-or-phux"
native_env = "{native_env}"
restore = "external-cli"
resume_args = {resume_args}
[launch]
command = ["agent"]
"#
        );
        assert!(
            matches!(parse(&text), Err(IntegrationError::Invalid(_))),
            "{text}"
        );
    }

    let wrapper_command = r#"command = ["sh", "${PHUX_PLUGIN_ROOT}/scripts/phux-agent-wrap.sh", "--name", "claude", "--kind", "claude", "--", "claude"]"#;
    for command in [r#"["sh", "-xc"]"#, r#"["/usr/bin/env", "sh", "-c"]"#] {
        let evaluator = CLAUDE
            .replace(wrapper_command, &format!("command = {command}"))
            .replace(
                r#"resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]"#,
                r#"resume_args = ["${PHUX_AGENT_SESSION_ID}"]"#,
            );
        assert!(matches!(
            parse(&evaluator),
            Err(IntegrationError::Invalid(_))
        ));
    }

    let fixed_wrapper = CLAUDE.replace(
        wrapper_command,
        r#"command = ["/bin/bash", "${PHUX_PLUGIN_ROOT}/trusted/wrapper.sh"]"#,
    );
    parse(&fixed_wrapper).expect("a plugin-owned fixed interpreter source is bounded");
}

#[test]
fn legacy_session_policy_without_resume_args_stays_launchable() {
    let template = parse(
        r#"
id = "legacy"
[session_identity]
mode = "native-or-phux"
native_env = "PHUX_LEGACY_SESSION_ID"
restore = "external-cli"
[launch]
command = ["legacy-agent"]
"#,
    )
    .expect("pre-resume template remains parseable");
    assert!(
        !template
            .session_identity
            .expect("session section")
            .supports_native_restore()
    );
}

#[test]
fn native_identity_bounds_and_controls_are_rejected() {
    let template = parse(CLAUDE).expect("valid");
    let session = template.session_identity.expect("session policy");
    for invalid in [
        String::new(),
        " padded".to_owned(),
        "padded ".to_owned(),
        "line\nbreak".to_owned(),
        "--dangerously-bypass-approvals-and-sandbox".to_owned(),
        "x".repeat(MAX_SESSION_ID_BYTES + 1),
    ] {
        assert!(
            matches!(
                session.resume_argv(&["claude".to_owned()], &invalid),
                Err(SessionResumeError::InvalidIdentity(_))
            ),
            "{invalid:?}"
        );
    }
}

/// Plugin-root expansion is per element, so shell metacharacters stay
/// inside one argument; extra args append verbatim.
#[test]
fn expansion_substitutes_per_element_and_appends_extra_args() {
    let command = vec![
        "sh".to_owned(),
        "${PHUX_PLUGIN_ROOT}/a b; rm -rf ~".to_owned(),
    ];
    let argv = expand_launch_argv(&command, Path::new("/root"), &["--resume".to_owned()]);
    assert_eq!(argv, ["sh", "/root/a b; rm -rf ~", "--resume"]);
}
