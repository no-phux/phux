/// Write an executable fake Claude named `claude` (the kind is identified
/// from the foreground process name) that paints the permission-dialog shape
/// Claude Code actually draws (`phux-agent-rules` fixture
/// `claude/blocked_permission.txt`: transcript above a rule, the dialog stem and
/// numbered options below) and then runs the hooks `pane` is asked to.
fn write_fake_claude(dir: &std::path::Path, pane: &common::InPane) -> PathBuf {
    let path = dir.join("claude");
    let script = concat!(
        "#!/bin/sh\n",
        "printf '\\033[2J\\033[H'\n",
        "echo 'some transcript output above the live chrome'\n",
        "echo ''\n",
        "printf '\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200",
        "\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200",
        "\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200",
        "\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\n'\n",
        "echo ' Bash command'\n",
        "echo ''\n",
        "echo '   touch /tmp/probe.txt'\n",
        "echo ''\n",
        "echo ' Do you want to proceed?'\n",
        "printf ' \\342\\235\\257 1. Yes\\n'\n",
        "echo '   2. Yes, and always allow access'\n",
        "echo '   3. No'\n",
        "echo ''\n",
        "echo ' Esc to cancel'\n",
    );
    crate::common::write_executable(&path, format!("{script}{}\n", pane.source()));
    path
}

/// Run the installed wrapper's hook entry point (`<shim> --phux-hook
/// <event>`) in the pane. `PHUX_AGENT_PHUX_BIN` is unset: the wrapper must
/// reach the binary baked in at install.
fn run_hook(pane: &common::InPane, shim: &std::path::Path, event: &str) {
    let out = pane.run(&format!("'{}' --phux-hook {event} </dev/null", shim.display()));
    // The wrapper swallows `phux` failures on purpose — a broken control
    // plane must never break the user's Claude — so a zero exit proves only
    // that the hook path ran. What it actually did is read off the record.
    assert_eq!(out.status, 0, "the {event} hook: {out:?}");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn the_generated_claude_shim_leaves_the_detector_armed_on_a_live_pane() {
    let home = tempfile::tempdir().expect("create temp HOME");
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).expect("create bin dir");
    let pane = common::InPane::new();
    let fake_claude = write_fake_claude(&bin, &pane);
    let data = home.path().join("data");

    // Install through the real verb, so what runs below is the shipped
    // generator's output and not a fixture that resembles it.
    let install = common::phux_cmd(crate::runner::phux_bin())
        .args(["agent", "install-claude", "--shell", "bash", "--real"])
        .arg(&fake_claude)
        .env("HOME", home.path())
        .env("XDG_DATA_HOME", &data)
        .stdin(Stdio::null())
        .output()
        .expect("run phux agent install-claude");
    assert!(
        install.status.success(),
        "install-claude exited {:?}; stderr={}",
        install.status.code(),
        String::from_utf8_lossy(&install.stderr)
    );
    let shim = data.join("phux").join("shims").join("claude");
    let installed = std::fs::read_to_string(&shim).expect("read the installed wrapper");
    // The staleness stamp `phux doctor` keys on; `--state` is `shim.rs`'s unit
    // test, not this one's.
    assert!(
        installed.contains("# phux-shim-schema: "),
        "the installed wrapper must carry its behavior stamp:\n{installed}"
    );

    let server = start_with_env(&[("PHUX_AGENT_STARTUP_GRACE_MS", TEST_STARTUP_GRACE_MS)]);
    let terminal_id = server.spawn_pane(&fake_claude);
    let target = format!("@{terminal_id}");

    // --- 1. SessionStart: identity only, and the detector fills state in ---
    run_hook(&pane, &shim, "start");
    let json = server.await_agent_state(&target, "blocked", DETECT_DEADLINE);
    let agent = &json["agents"][0];
    assert_eq!(
        agent["sources"][0]["kind"], "agent_record",
        "the shim's write must be the authority the report reads: {json}"
    );
    assert_eq!(
        agent["agent"]["label"], "claude",
        "the shim's name survives the detector's state write: {json}"
    );
    assert_eq!(
        agent["agent"]["kind"], "claude",
        "and so does its kind: {json}"
    );

    // --- 2. The per-hook `blocked` write must not clobber the derived state -
    for _ in 0..3 {
        run_hook(&pane, &shim, "blocked");
    }
    let observed = server.states_over(&target, HOLD_WINDOW);
    assert_eq!(observed, vec!["blocked".to_owned()]);

    // --- 3. The counterfactual: schema 1's declaration disarms the detector -
    server.agent(&[
        "set", &target, "--name", "claude", "--kind", "claude", "--state", "idle",
    ]);
    let observed = server.states_over(&target, HOLD_WINDOW);
    assert_eq!(observed, vec!["idle".to_owned()]);
}
