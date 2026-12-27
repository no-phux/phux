//! `phux send-keys` key names against a real server and a real pty.

use std::time::Duration;

use crate::common::{self, ServerGuard};

/// The pane echoes each line back with control bytes in caret form.
fn cat_v_server(prefix: &str) -> ServerGuard {
    ServerGuard::builder(prefix)
        .seed_command("exec cat -v")
        .start()
}

fn screen(server: &ServerGuard) -> String {
    server.run(&["snapshot", "work"]).1
}

/// The keybinding and tmux names reach the program as the keys they name,
/// never as their own letters.
#[test]
fn send_keys_types_every_named_key_as_the_key() {
    let server = cat_v_server("send-keys-names");
    server.success(&[
        "send-keys",
        "work",
        "[",
        "F1",
        "PageUp",
        "PPage",
        "NPage",
        "Delete",
        "DC",
        "IC",
        "BTab",
        "C-Space",
        "]",
        "Enter",
    ]);
    // `cat -v` prints ESC as `^[` and NUL as `^@`.
    let want = "[^[OP^[[5~^[[5~^[[6~^[[3~^[[3~^[[2~^[[Z^@]";
    let shown = common::await_value(
        "the keys in the pane",
        Duration::from_secs(20),
        || screen(&server),
        |text| text.contains(want),
    );
    assert!(!shown.contains("PageUp"), "{shown}");
}

/// A word one typo from a key name is refused with the usage exit code and
/// echoed back, and nothing reaches the program.
#[test]
fn send_keys_refuses_a_mistyped_key_name_and_sends_nothing() {
    let server = cat_v_server("send-keys-typo");
    let (code, _, stderr) = server.run(&["send-keys", "work", "before", "PageUpp", "Enter"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(
        stderr.contains("'PageUpp'") && stderr.contains("PageUp"),
        "{stderr}"
    );
    server.success(&["send-keys", "work", "after", "Enter"]);
    let shown = common::await_value(
        "the follow-up line",
        Duration::from_secs(20),
        || screen(&server),
        |text| text.contains("after"),
    );
    assert!(!shown.contains("before"), "{shown}");
}

/// `phux send --submit` with stdin: the pane reads the text as one line
/// ending in the submit, without the trailing newline `printf` added.
#[test]
fn send_submit_reads_stdin_and_submits_it_once() {
    use std::io::Write as _;
    let server = ServerGuard::builder("send-submit")
        .seed_command(r#"exec sh -c 'while IFS= read -r line; do echo "got[$line]"; done'"#)
        .start();
    let mut send = server.cmd(&["send", "--submit", "work"]);
    let mut child = send
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn phux send");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"ship it\r\n")
        .expect("write stdin");
    assert!(child.wait().expect("wait").success());
    server.success(&["send-keys", "work", "done", "Enter"]);
    let shown = common::await_value(
        "the submitted line",
        Duration::from_secs(20),
        || screen(&server),
        |text| text.contains("got[done]"),
    );
    assert!(shown.contains("got[ship it]"), "{shown}");
    assert!(!shown.contains("got[]"), "one newline is dropped: {shown}");
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn send_submit_counts_events_before_a_tagged_pane_times_out() {
    let server = cat_v_server("submit-tag");
    server.success(&["tag", "add", "work", "batch"]);
    server.success(&["new", "--json", "-s", "writing", "--", "/bin/cat"]);
    server.success(&["tag", "add", "writing", "batch"]);
    server.success(&["send-keys", "writing", "ready", "Enter"]);
    let mut tui = common::PtyAttach::start(&server.socket, &["writing"], (80, 24), &[]);
    tui.await_painted(&["ready"], Duration::from_secs(20));
    tui.send(b"x");
    common::await_value(
        "pending input on the second pane",
        Duration::from_secs(20),
        || server.run(&["snapshot", "writing"]).1,
        |text| text.contains('x'),
    );
    let (code, _, stderr) = server.run(&[
        "send",
        "--submit",
        "--when-quiet",
        "1s",
        "--timeout",
        "500ms",
        "#batch",
        "test",
    ]);
    assert_eq!(code, 124, "{stderr}");
    assert!(
        stderr.contains("earlier panes received 2 events"),
        "{stderr}"
    );
}
