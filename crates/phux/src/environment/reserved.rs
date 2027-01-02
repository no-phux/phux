//! Every `PHUX_*` environment variable there is.
//!
//! phux owns the `PHUX_` prefix: a plugin, a distro or a script names its
//! own variables some other way. That makes an unlisted `PHUX_*` variable a
//! mistake (a typo, or a name from another version), which [`unknown`]
//! finds. The settings a user sets are [`super::ENV_VARS`]; the groups here
//! are the rest. `tools/src/policy/env-names.test.ts` holds the repository
//! to this table.

use std::ffi::OsStr;

/// The prefix phux owns.
pub(crate) const PREFIX: &str = "PHUX_";

/// Variables with one purpose.
pub(crate) struct EnvGroup {
    pub(crate) title: &'static str,
    /// Who sets them and who reads them.
    pub(crate) about: &'static str,
    pub(crate) names: &'static [&'static str],
}

/// Names that are open-ended by design: `(prefix, suffix, meaning)`.
pub(crate) const FAMILIES: &[(&str, &str, &str)] = &[
    (
        "PHUX_",
        "_SESSION_ID",
        "the native session id an agent integration's `[session_identity] native_env` names",
    ),
    (
        "PHUX_NATIVE_",
        "",
        "reserved for the native agent host; a launch that sets one is refused",
    ),
    (
        "PHUX_TEST_",
        "",
        "test hooks; debug builds and the repository's own tests read them",
    ),
];

/// Every reserved name outside [`super::ENV_VARS`].
pub(crate) const RESERVED: &[EnvGroup] = &[
    EnvGroup {
        title: "Set in a pane",
        about: "The server sets these for the program a pane runs. `PHUX_TERMINAL_ID` \
                is the pane's id as bare digits; `phux` verbs read it to mean \"this pane\" \
                in a process that still runs there. `PHUX_TERMINAL_SERVER` is the \
                socket of the server that gave that id, also where you set \
                `PHUX_SOCKET` to another one.",
        names: &[
            "PHUX_FD_SHRINK_CWD",
            "PHUX_FD_SHRINK_STRICT_CWD",
            "PHUX_TERMINAL_ID",
            "PHUX_TERMINAL_SERVER",
            "PHUX_ZDOTDIR",
        ],
    },
    EnvGroup {
        title: "Set for a creator",
        about: "phux sets it for a creator that it starts, and all that this one \
                starts inherits it: the socket of the server that it makes blocks \
                for. By it that server knows that a program is not you.",
        names: &["PHUX_CREATOR_SERVER"],
    },
    EnvGroup {
        title: "Set for an agent",
        about: "phux sets these when it starts or wraps an agent, and the agent \
                integrations read them. A launch template spells two of them as \
                `${PHUX_AGENT_SESSION_ID}` and `${PHUX_RESUME_TOKEN}`.",
        names: &[
            "PHUX_AGENT_ADDRESS",
            "PHUX_AGENT_EMIT_RAW",
            "PHUX_AGENT_ID",
            "PHUX_AGENT_KIND",
            "PHUX_AGENT_NAME",
            "PHUX_AGENT_PHUX_BIN",
            "PHUX_AGENT_PID",
            "PHUX_AGENT_REPORTING",
            "PHUX_AGENT_TRANSCRIPT",
            "PHUX_BIN",
            "PHUX_RESUME_TOKEN",
        ],
    },
    EnvGroup {
        title: "Set for hooks, plugin actions and link handlers",
        about: "phux sets these for a command it runs on an event, a plugin action or \
                an opened link. [Plugins](../plugins.md) says which command gets which.",
        names: &[
            "PHUX_ACTION_CONTEXT",
            "PHUX_BRANCH",
            "PHUX_CLIENT_ID",
            "PHUX_EVENT",
            "PHUX_EXIT_CODE",
            "PHUX_FOCUS",
            "PHUX_FROM",
            "PHUX_LINK_CWD",
            "PHUX_LINK_HOST",
            "PHUX_LINK_LINE",
            "PHUX_LINK_PANE",
            "PHUX_LINK_PATH",
            "PHUX_LINK_URL",
            "PHUX_PANE",
            "PHUX_PLUGIN_ACTION_ID",
            "PHUX_PLUGIN_EVENT_ID",
            "PHUX_PLUGIN_ID",
            "PHUX_PLUGIN_INVOCATION",
            "PHUX_PLUGIN_NAME",
            "PHUX_PLUGIN_PANE_ID",
            "PHUX_PLUGIN_ROOT",
            "PHUX_PLUGIN_STATE",
            "PHUX_PLUGIN_STATE_ROOT",
            "PHUX_PLUGIN_VERSION",
            "PHUX_REPO",
            "PHUX_SESSION",
            "PHUX_TO",
            "PHUX_WINDOW",
            "PHUX_WORKTREE",
        ],
    },
    EnvGroup {
        title: "Read by the agent integrations",
        about: "Settings of the packages under `integrations/`, which run the `phux` CLI.",
        names: &[
            "PHUX_AGENT_TIMEOUT",
            "PHUX_CONTEXT_AWARENESS",
            "PHUX_TARGET",
        ],
    },
    EnvGroup {
        title: "Read by the MCP server",
        about: "Set for a `phux mcp` that is to have the tools for shares and no others. It \
                limits the tools and not the shares.",
        names: &["PHUX_SHARE_KEY"],
    },
    EnvGroup {
        title: "Passed between phux processes",
        about: "One phux process sets these for another: an upgrade handoff, a service \
                manager's unit, an ssh bridge. Setting one by hand is not supported.",
        names: &[
            "PHUX_ASKPASS",
            "PHUX_EDGE_CODE",
            "PHUX_EDGE_TOKEN",
            "PHUX_MCP_PID",
            "PHUX_PROBE_BUILD_KIND",
            "PHUX_PROBE_UPGRADE_BLOB",
            "PHUX_RECOVERY_TEST_SOCKET",
            "PHUX_SERVICE_MANAGED",
            "PHUX_UNSEEDED",
            phux_resource::handoff_env::LOG_LEVEL_ENV,
            phux_resource::handoff_env::PRIVACY_AT_START_ENV,
            "PHUX_UPGRADE_SNAPSHOT_DIR",
            "PHUX_UPGRADE_SOURCE_EXE",
            phux_resource::handoff_env::STORE_LOCK_ENV,
            "PHUX_WAY",
        ],
    },
    EnvGroup {
        title: "Unstable",
        about: "Read by the binary for tuning, diagnosis and maintainers' own verbs. \
                They can change or go without notice. `PHUX_BLOOD_TUI` names \
                the terminal UI to run in place of phux's own, and `PHUX_WEB_PAGE` the \
                directory with the page that `phux web` gives out. `PHUX_WORKLOAD_MTLS` is retired \
                and refused with the setting that replaced it; `PHUX_WT_ADDR` is \
                retired with the WebTransport listener and ignored with a warning.",
        names: &[
            "PHUX_AGENT_IDENTIFY_RECHECK_MS",
            "PHUX_AGENT_STARTUP_GRACE_MS",
            "PHUX_BLOOD_TUI",
            "PHUX_BRIDGE_WRITE_TIMEOUT_MS",
            "PHUX_DEMO_PANE",
            "PHUX_DIRECT_PROBE_TIMEOUT_MS",
            "PHUX_DISTROS_DIR",
            "PHUX_ECHO_FAST",
            "PHUX_ECHO_HOPS",
            "PHUX_ENSURE_TIMEOUT_SECS",
            "PHUX_FIRST_QUIC_PORT",
            "PHUX_FRAME_INTERVAL_MS",
            "PHUX_INPUT_GRACE_MS",
            "PHUX_NO_PANE_SCOPE",
            "PHUX_PLUGIN_GIT_TIMEOUT_MS",
            "PHUX_REC_MARK_DIR",
            "PHUX_RENDER_PROF",
            "PHUX_REQUIRE_PAIRED",
            "PHUX_TTY_READINESS",
            "PHUX_WEB_PAGE",
            "PHUX_WORKLOAD_MTLS",
            "PHUX_WORK_IDLE_EXIT_SECS",
            "PHUX_WSL_DISTRO",
            "PHUX_WT_ADDR",
        ],
    },
    EnvGroup {
        title: "Read by the installer",
        about: "The install script reads these; [Install](../install.md) documents the \
                ones meant to be set.",
        names: &[
            "PHUX_CHANNEL",
            "PHUX_DESKTOP_APPLICATIONS_DIR",
            "PHUX_DESKTOP_EXEC",
            "PHUX_DESKTOP_ICON",
            "PHUX_INSTALL_DIR",
            "PHUX_NO_MODIFY_PATH",
            "PHUX_NO_REPO",
            "PHUX_NO_SERVICE",
            "PHUX_OS_RELEASE",
            "PHUX_REPO_URL",
            "PHUX_REQUIRE_SIGNATURE",
            "PHUX_VERSION",
        ],
    },
    EnvGroup {
        title: "Repository tooling",
        about: "The build, the test runners, the release workflows and the development \
                scripts of the phux repository. Normal product builds do not use these as \
                runtime settings; optional qualification builds may read explicit test switches.",
        names: &[
            "PHUX_AUTO_RELEASE",
            "PHUX_BASE_SHA",
            "PHUX_BINARY",
            "PHUX_BLESS_FROZEN",
            "PHUX_BLESS_WEB_FIXTURE",
            "PHUX_BLOOD_CLIENT",
            "PHUX_BUILD_BLOOD",
            "PHUX_BUILD_CHANNEL",
            "PHUX_BUILD_SHA",
            "PHUX_CI_MBX",
            "PHUX_DECODE_FUZZ_ITERS",
            "PHUX_DECODE_FUZZ_SEED",
            "PHUX_DEMO_REPO",
            "PHUX_DESKTOP_DEV_SOCKET",
            "PHUX_DEV_CODESIGN_IDENTITY",
            "PHUX_E2E",
            "PHUX_ENV",
            "PHUX_FFI_IOS_DEPLOYMENT_TARGET",
            "PHUX_FFI_MACOS_DEPLOYMENT_TARGET",
            "PHUX_GALLERY_OWNER",
            "PHUX_GLIBC_MAX",
            "PHUX_LIVE_PATH_TABLE_ONLY",
            "PHUX_MACOS_MIN_MAX",
            "PHUX_MBX_EXPORT_HEADROOM",
            "PHUX_MINISIGN_SECRET_KEY",
            "PHUX_NEXTEST_FILTERSET",
            "PHUX_NEXTEST_PARTITION",
            "PHUX_NO_FORGE",
            "PHUX_NO_MBX",
            "PHUX_NVIM_BIN",
            "PHUX_P2P_DIR",
            "PHUX_PACKAGES_GPG_KEY",
            "PHUX_PACKAGES_PUBLIC_KEY",
            "PHUX_PACKAGES_URL",
            "PHUX_PERF_BASELINE_UPDATE",
            "PHUX_PHONE_CONFIG",
            "PHUX_PHONE_HOME",
            "PHUX_PHONE_REPO",
            "PHUX_PIXELS_DUMP",
            "PHUX_PI_REAL_SMOKE",
            "PHUX_PRIMARY_CHECKOUT",
            "PHUX_PRUNE_BASE",
            "PHUX_RELEASE_ARTIFACT",
            "PHUX_REV",
            "PHUX_RUNE_FEATURES",
            "PHUX_RUNE_QUALIFICATION",
            "PHUX_SCRUB_CANARY",
            "PHUX_SOAK_ROUNDS",
            "PHUX_TOOLCHAIN_DIR",
            "PHUX_TRACE_DIR",
            "PHUX_UNIT_MODE",
            "PHUX_UNIT_TARGETS",
            "PHUX_UPDATE_MIGRATE_GOLDENS",
            "PHUX_UPDATE_WIRE_SCHEMA",
            "PHUX_WORKTREE_LEASE_SECONDS",
            "PHUX_WORKTREE_OWNER",
            "PHUX_WORKTREE_TAKEOVER",
            "PHUX_WORK_TEST_CHILD",
            "PHUX_WORK_TEST_EXPECT_BUSY",
            "PHUX_WORK_TEST_OP",
            "PHUX_WORK_TEST_OWNED",
            "PHUX_WORK_TEST_PATH",
            "PHUX_WORK_TEST_TITLE",
        ],
    },
];

/// Whether `name` is a variable phux owns and knows.
pub(crate) fn is_known(name: &str) -> bool {
    super::ENV_VARS.iter().any(|spec| spec.name == name)
        || RESERVED.iter().any(|group| group.names.contains(&name))
        || FAMILIES.iter().any(|(prefix, suffix, _)| {
            name.len() > prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        })
}

/// The `PHUX_*` names in `names` that nothing declares, sorted. A name that
/// is not UTF-8 cannot be a declared one and is reported in its lossy form.
pub(crate) fn unknown_in<'a>(names: impl IntoIterator<Item = &'a OsStr>) -> Vec<String> {
    let mut unknown: Vec<String> = names
        .into_iter()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with(PREFIX) && !is_known(name))
        .collect();
    unknown.sort_unstable();
    unknown.dedup();
    unknown
}

/// [`unknown_in`] over this process's environment.
pub(crate) fn unknown() -> Vec<String> {
    let names: Vec<_> = std::env::vars_os().map(|(name, _)| name).collect();
    unknown_in(names.iter().map(std::ffi::OsString::as_os_str))
}

/// The one-line report for `names`, or `None` when there are none.
pub(crate) fn report(names: &[String]) -> Option<String> {
    let (verb, noun) = match names {
        [] => return None,
        [_] => ("is not a variable", "it"),
        _ => ("are not variables", "them"),
    };
    Some(format!(
        "{} {verb} phux reads; unset {noun} (`phux help environment` lists the settings)",
        names.join(", ")
    ))
}

/// Say on stderr which `PHUX_*` variables nothing reads, when a person is
/// there to see it. A script's stderr is left alone: one version of phux
/// can run in a pane of another that exports a name it does not know, and
/// `phux doctor` reports the same list.
pub(crate) fn warn_unknown() {
    use std::io::IsTerminal as _;

    if !std::io::stderr().is_terminal() {
        return;
    }
    if let Some(message) = report(&unknown()) {
        crate::output::diagnostic(crate::output::Severity::Warn, format_args!("{message}"));
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{FAMILIES, PREFIX, RESERVED, is_known, report, unknown_in};
    use crate::environment::ENV_VARS;

    #[test]
    fn a_typo_is_unknown_and_declared_names_are_not() {
        let names = [
            "PHUX_SOCKT",
            "PHUX_SOCKET",
            "PHUX_SHARE_KEY",
            "PHUX_TERMINAL_ID",
            "PHUX_CLAUDE_SESSION_ID",
            "PHUX_TEST_ANYTHING",
            "PHUX_NATIVE_HOST_SPEC",
            "PHUX_THING",
            "PATH",
            "PHUXISH",
        ]
        .map(OsStr::new);
        assert_eq!(unknown_in(names), ["PHUX_SOCKT", "PHUX_THING"]);
    }

    #[test]
    fn a_family_needs_a_member_name() {
        for bare in [
            "PHUX_TEST_",
            "PHUX_NATIVE_",
            "PHUX__SESSION_ID",
            "PHUX_SESSION_ID",
        ] {
            assert!(!is_known(bare), "{bare} names nothing");
        }
    }

    #[test]
    fn every_reserved_name_is_listed_once_in_order_under_the_prefix() {
        let mut all: Vec<&str> = Vec::new();
        for group in RESERVED {
            assert!(
                group.names.is_sorted(),
                "{}: keep names sorted",
                group.title
            );
            all.extend(group.names);
        }
        all.extend(
            ENV_VARS
                .iter()
                .map(|spec| spec.name)
                .filter(|name| name.starts_with(PREFIX)),
        );
        for name in &all {
            assert!(name.starts_with(PREFIX), "{name} is outside the prefix");
            let covered = FAMILIES.iter().any(|(prefix, suffix, _)| {
                name.len() > prefix.len() + suffix.len()
                    && name.starts_with(prefix)
                    && name.ends_with(suffix)
            });
            assert!(!covered, "{name} is already in a family");
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count, "a name is listed twice");
    }

    #[test]
    fn the_report_names_every_variable_and_is_silent_for_none() {
        assert_eq!(report(&[]), None);
        let one = report(&["PHUX_THING".to_owned()]).expect("one");
        assert!(one.starts_with("PHUX_THING is not a variable phux reads; unset it"));
        let two = report(&["PHUX_THING".to_owned(), "PHUX_OTHER".to_owned()]).expect("two");
        assert!(two.starts_with("PHUX_THING, PHUX_OTHER are not variables phux reads; unset them"));
    }
}
