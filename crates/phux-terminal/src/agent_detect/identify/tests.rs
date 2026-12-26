use super::{
    Occupancy, Occupant, foreground_occupancy, kind_for_sure, kind_from_argv, pane_occupant,
};
use crate::agent_detect::rules::{ManifestSpec, RuleSet};

fn rules() -> RuleSet {
    let spec: ManifestSpec = toml::from_str(
        r#"
kind = "claude"
binaries = ["claude", "claude-code"]
"#,
    )
    .expect("manifest parses");
    let mut set = RuleSet::default();
    set.install(spec).expect("compiles");
    set
}

#[test]
fn pane_shell_requires_the_child_pgid_and_a_known_shell() {
    let login = pane_occupant(42, Some(42), &["-zsh".to_owned()], None);
    assert_eq!(login.foreground, "zsh");
    assert!(login.is_pane_shell);

    assert!(!pane_occupant(43, Some(42), &["zsh".to_owned()], None).is_pane_shell);
    assert!(!pane_occupant(42, Some(42), &["vim".to_owned()], None).is_pane_shell);

    // A shell started as a program, not to read commands, is that program.
    assert!(pane_occupant(42, Some(42), &argv(&["zsh", "-l", "--login"]), None).is_pane_shell);
    assert!(!pane_occupant(42, Some(42), &argv(&["/bin/sh", "/tmp/ask.sh"]), None).is_pane_shell);
    assert!(!pane_occupant(42, Some(42), &argv(&["bash", "-lc", "read a"]), None).is_pane_shell);
    assert!(!pane_occupant(42, Some(42), &argv(&["fish", "--command=read"]), None).is_pane_shell);
}

/// `phux launch claude` runs the agent under its `sh` wrapper, which leads
/// the foreground group: the pane is the agent's, so lists name it
/// `claude · repo`, not `sh · repo`. A program that names itself keeps
/// its own name.
#[test]
fn a_wrapped_agent_is_the_foreground_not_its_wrapper() {
    let foreground = |parts: &[&str]| {
        pane_occupant(42, Some(42), &argv(parts), kind(parts).as_deref()).foreground
    };
    let launched = [
        "sh",
        "/plugins/agent-tools/scripts/phux-agent-wrap.sh",
        "--name",
        "claude",
        "--kind",
        "claude",
        "--",
        "claude",
    ];
    assert_eq!(foreground(&launched), "claude");
    assert_eq!(foreground(&["node", "/opt/claude-code/cli.js"]), "claude");
    assert_eq!(foreground(&["claude-code"]), "claude-code");
    assert_eq!(foreground(&["node", "/opt/other/server.js"]), "node");
    assert_eq!(foreground(&["-zsh"]), "zsh");
}

/// `bash` says nothing about a pane that builds, so its record has the name of
/// the script; never a folder, an argument or code, which may be private.
#[test]
fn an_interpreter_tells_the_file_name_of_its_script() {
    let script =
        |parts: &[&str]| pane_occupant(42, Some(42), &argv(parts), kind(parts).as_deref()).script;
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        script(&["bash", "/home/me/build.sh", "key"]),
        named("build.sh")
    );
    assert_eq!(
        script(&["bash", "-euo", "pipefail", "./build.sh"]),
        named("build.sh")
    );
    assert_eq!(script(&["python3", "-u", "tools/gen.py"]), named("gen.py"));
    assert_eq!(script(&["bun", "run", "dev"]), named("dev"));
    assert_eq!(script(&["bash", "-lc", "deploy secret"]), None);
    assert_eq!(script(&["node", "-e", "run(1)"]), None);
    assert_eq!(script(&["-zsh"]), None);
    assert_eq!(script(&["vim", "notes.md"]), None);
    assert_eq!(script(&["node", "/opt/claude-code/cli.js"]), None);
}

/// Everybody who sees the pane sees the name, so it is never an argument.
#[test]
fn a_script_name_is_never_an_argument() {
    let script = |line: &str| {
        let parts: Vec<&str> = line.split(' ').collect();
        pane_occupant(42, Some(42), &argv(&parts), None).script
    };
    for (line, name) in [
        ("python -m mycli login --password hunter.2", Some("mycli")),
        ("python3 -um http.server 8000", Some("http.server")),
        ("python -W ignore tools/gen.py key.1", Some("gen.py")),
        ("python -Werror gen.py key.1", Some("gen.py")),
        ("bash -x deploy user.secret", Some("deploy")),
        ("bash +e deploy user.secret", Some("deploy")),
        ("bash -- deploy user.secret", Some("deploy")),
        ("deno run -A main.ts key.1", Some("main.ts")),
        ("node --inspect dist/server.js key.1", Some("server.js")),
        ("python -mmycli hunter.2", None),
        ("python - hunter.2", None),
        ("bash -s hunter.2", None),
        ("env TOKEN=a.b prog", None),
        ("npx --token hunter.2 pkg", None),
        ("node --title hunter2 a/server.js", None),
        ("deno run https://me:hunter2@host/x.ts?key=1", None),
    ] {
        assert_eq!(script(line).as_deref(), name, "{line}");
    }
}

/// A shell or interpreter running a program is a host the server may name
/// after the agent declared in the pane; the pane's own shell and a program
/// that names itself are not.
#[test]
fn a_host_is_a_runtime_running_a_program_not_the_pane_shell() {
    let host = |parts: &[&str]| pane_occupant(42, Some(42), &argv(parts), None).host;
    assert!(host(&["sh", "/scripts/phux-agent-wrap.sh", "--", "mybot"]));
    assert!(host(&["python3", "mybot.py"]));
    assert!(!host(&["-zsh"]));
    assert!(!host(&["mybot"]));
}

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_owned()).collect()
}

/// A shell or a console that found an agent's name somewhere runs what is
/// typed.
#[test]
fn only_an_agent_for_sure_gets_an_answer_typed() {
    let sure = |parts: &[&str]| kind_for_sure(&argv(parts), &rules());
    for agent in [
        &["claude", "--resume"][..],
        &["/home/me/.local/bin/claude"],
        &["node", "/usr/bin/claude"],
        &["node", "--no-warnings", "/lib/claude/cli.js"],
        &["sh", "/tmp/phux-agent-wrap.sh", "--", "claude"],
    ] {
        assert_eq!(sure(agent).as_deref(), Some("claude"), "{agent:?}");
    }
    for other in [
        &[][..],
        &["bash"],
        &["-zsh"],
        &["vim", "claude"],
        &["ssh", "host", "claude"],
        &["/opt/claude/bin/fish"],
        &["/opt/claude/bin/dash"],
        &["bash", "--rcfile", "/home/me/claude/rc.sh", "-i"],
        &["python3", "-i", "/home/me/claude/tool.py"],
        &["node", "--interactive", "/lib/claude/cli.js"],
    ] {
        assert_eq!(sure(other), None, "{other:?}");
    }
}

fn kind(parts: &[&str]) -> Option<String> {
    kind_from_argv(&argv(parts), &rules())
}

/// Identity comes from argv0's basename or a path component (version-pinned
/// and node-hosted installs), through wrappers and their flags, matched
/// case-insensitively; shells, data paths, and unrelated programs are not
/// agents.
#[test]
fn kind_from_argv_identifies_agents_and_nothing_else() {
    let claude = Some("claude");
    let cases: &[(&[&str], Option<&str>)] = &[
        (&["claude"], claude),
        (&["/usr/local/bin/claude"], claude),
        (&["/home/u/.local/share/claude/versions/2.1.207"], claude),
        (
            &[
                "node",
                "/home/u/.npm/lib/node_modules/@anthropic-ai/claude-code/cli.js",
            ],
            claude,
        ),
        (
            &["node", "--enable-source-maps", "/opt/claude-code/cli.js"],
            claude,
        ),
        (&["CLAUDE"], claude),
        (&["-zsh"], None),
        (&["/bin/zsh"], None),
        // A shell command merely mentioning an agent path is not that agent.
        (&["sh", "-c", "cd /home/u/claude/notes && make"], None),
        (&["bash", "-c", "grep -r claude ."], None),
        // A data path handed to a non-wrapper program is never considered.
        (&["vim", "/home/u/claude/notes.md"], None),
        (&["cat", "/opt/claude-code/cli.js"], None),
        (&["htop"], None),
        (&["node", "/opt/other/server.js"], None),
        (&[], None),
    ];
    for &(parts, want) in cases {
        assert_eq!(kind(parts).as_deref(), want, "{parts:?}");
    }
}

/// Gemini CLI's foreground argv as observed from 0.63.0 under npx: the
/// pgid leader is `node <bin>/gemini`, its heap-sized relaunch shares the
/// group, and the agent-tools plugin launches it behind its wrapper.
#[test]
fn shipped_rules_identify_the_observed_gemini_argv() {
    let rules = crate::agent_detect::rules::global();
    let bin = "/Users/u/.npm/_npx/d07ada7b4a99c96e/node_modules/.bin/gemini";
    for parts in [
        &["node", bin][..],
        &["/opt/node/bin/node", "--max-old-space-size=24576", bin][..],
        &[
            "sh",
            "/plugins/agent-tools/scripts/phux-agent-wrap.sh",
            "--name",
            "gemini",
            "--kind",
            "gemini",
            "--",
            "gemini",
        ][..],
    ] {
        assert_eq!(
            kind_from_argv(&argv(parts), &rules).as_deref(),
            Some("gemini"),
            "{parts:?}"
        );
    }
}

// --- occupancy: the un-answerable question is its own value ------------

/// No PTY, a dead or bogus fd, or a non-tty fd is unresolved, never vacant:
/// none of them is an observation.
#[test]
fn an_unobservable_fd_is_unresolved_never_vacant() {
    use std::os::fd::AsRawFd;
    let file = tempfile::tempfile().expect("temp file");
    for fd in [None, Some(-1), Some(i32::MAX), Some(file.as_raw_fd())] {
        assert_eq!(
            foreground_occupancy(fd, &rules()),
            Occupancy::Unresolved,
            "{fd:?}"
        );
    }
}

// --- against a real kernel ---------------------------------------------

/// Spawn `program` in a real PTY and resolve its occupancy once it has
/// exec'd (it prints a banner) and owns the foreground group.
#[cfg(unix)]
fn occupancy_of(program: &std::path::Path, rules: &RuleSet) -> Occupancy {
    use std::io::Read as _;
    use std::sync::mpsc;
    use std::time::Duration;

    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty");
    let mut reader = pair.master.try_clone_reader().expect("clone reader");
    let mut child = pair
        .slave
        .spawn_command(CommandBuilder::new(program))
        .expect("spawn");
    let child_pid =
        i32::try_from(child.process_id().expect("a live child has a pid")).expect("pid fits");
    let fd = pair.master.as_raw_fd().expect("a real pty has a raw fd");

    // Wait for the banner: proof that the script's image is live.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 128];
        let mut seen = Vec::new();
        while let Ok(read) = reader.read(&mut buf) {
            if read == 0 {
                break;
            }
            seen.extend_from_slice(&buf[..read]);
            if seen.windows(READY.len()).any(|w| w == READY.as_bytes()) {
                let _ = tx.send(());
                return;
            }
        }
    });
    let started = rx.recv_timeout(Duration::from_secs(10)).is_ok();

    let mut seen = Occupancy::Unresolved;
    for _ in 0..100 {
        seen = foreground_occupancy(Some(fd), rules);
        if measured_pgid(&seen) == Some(child_pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();

    assert!(started, "the child never printed its banner");
    assert_eq!(
        measured_pgid(&seen),
        Some(child_pid),
        "the child never took the terminal; nothing was measured: {seen:?}",
    );
    seen
}

#[cfg(unix)]
const fn measured_pgid(seen: &Occupancy) -> Option<i32> {
    match seen {
        Occupancy::Unresolved => None,
        Occupancy::Vacant { pgid } => Some(*pgid),
        Occupancy::Agent { occupant, .. } => Some(occupant.pgid),
    }
}

/// The banner [`occupancy_of`] waits for.
#[cfg(unix)]
const READY: &str = "phux-ready";

/// Write an executable script that announces itself and idles.
#[cfg(unix)]
fn write_script(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\necho {READY}\nsleep 30\n")).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// The pgid comes from the kernel, and (where the platform answers) the
/// leader's start time is real and stable across readings.
#[cfg(unix)]
#[test]
fn a_live_agent_in_a_real_pty_carries_its_real_process_group() {
    let dir = tempfile::tempdir().expect("tempdir");
    let agent = write_script(dir.path(), "claude");
    let Occupancy::Agent { kind, occupant } = occupancy_of(&agent, &rules()) else {
        panic!("a live agent in a real pty must resolve");
    };
    assert_eq!(kind, "claude", "identity comes from argv[0]");
    assert!(
        occupant.pgid > 0,
        "a real process group id, not a placeholder"
    );
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        let started = occupant.started.expect("linux and macos both answer this");
        assert!(started > 0, "a real start time, not a placeholder");
        assert!(
            occupant.same(Occupant::new(occupant.pgid, Some(started))),
            "a stable reading must not read as a new occupant",
        );
    }
}

// --- occupant identity is the PAIR ----------------------

/// An occupant is the (pgid, start time) pair: a recycled pgid with a new
/// start time is someone else, while an unknown start time degrades to the
/// pgid comparison rather than reading as a restart.
#[test]
fn occupant_identity_is_the_pgid_and_start_time_pair() {
    let cases = [
        ((4242, Some(1_000)), (4242, Some(2_000)), false),
        ((4242, Some(1_000)), (4242, Some(1_000)), true),
        ((1, Some(9)), (2, Some(9)), false),
        ((1, None), (2, None), false),
        ((4242, Some(1_000)), (4242, None), true),
        ((4242, None), (4242, Some(1_000)), true),
        ((4242, None), (4242, None), true),
    ];
    for ((a, sa), (b, sb), same) in cases {
        let got = Occupant::new(a, sa).same(Occupant::new(b, sb));
        assert_eq!(got, same, "({a}, {sa:?}) vs ({b}, {sb:?})");
    }
}

/// A non-agent foreground is a vacancy answer, not unresolved.
#[cfg(unix)]
#[test]
fn a_live_non_agent_in_a_real_pty_is_vacant_not_unresolved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let other = write_script(dir.path(), "definitely-not-an-agent");
    match occupancy_of(&other, &rules()) {
        Occupancy::Vacant { pgid } => assert!(pgid > 0),
        other => panic!("a live non-agent must be observed as vacant: {other:?}"),
    }
}
