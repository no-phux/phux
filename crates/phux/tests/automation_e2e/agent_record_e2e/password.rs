/// The occupant record's `password` follows a real tty: on while a prompt
/// reads with echo off in line mode, as `sudo` does, and off once it ends
/// and while a full-screen program reads raw with echo off.
#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn the_occupant_record_marks_a_password_prompt_and_not_raw_mode() {
    let home = tempfile::tempdir().expect("create temp dir");
    let script = home.path().join("prompt");
    common::write_executable(
        &script,
        "#!/bin/sh\n\
         stty -echo\n\
         printf 'Password: '\n\
         read secret\n\
         printf '\\nraw: '\n\
         stty -icanon min 1\n\
         dd bs=1 count=1 >/dev/null 2>&1\n\
         stty sane\n\
         printf '\\ndone\\n'\n\
         sleep 60\n",
    );
    let server = ServerGuard::start("password-prompt");
    let target = format!("@{}", server.spawn_pane(&script));
    let pane = phux_protocol::ids::ResourceId::local(target[1..].parse().expect("pane id"));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    let password = |want: bool, what: &str| {
        crate::common::await_value(
            what,
            DETECT_DEADLINE,
            || rt.block_on(phux_client::agent_meta::read_pane_occupant(&server.socket, &pane)),
            |record| record.as_ref().is_some_and(|r| r.password == want),
        )
        .expect(what)
    };
    password(true, "the prompt marks the record");
    server.success(&["send-keys", &target, "hunter2", "Enter"]);
    password(false, "raw mode with echo off is no password");
    server.success(&["send-keys", &target, "x"]);
    let shot = || server.run_with_env(&["snapshot", &target], &[]);
    crate::common::await_value("the script finished", DETECT_DEADLINE, shot, |s| s.contains("done"));
    assert!(!shot().contains("hunter2"), "the password never echoed: {}", shot());
    assert!(!password(false, "after the prompt").password);
}
