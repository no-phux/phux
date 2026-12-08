//! `phux clipboard` end to end: a copy in a pane reaches the attached TUI's
//! terminal as OSC 52, and a paste under the default `clipboard-read =
//! "deny"` fails naming the policy.

use std::time::Duration;

use crate::common::{PtyAttach, ServerGuard};

const WAIT: Duration = Duration::from_secs(20);

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_copy_reaches_the_attached_terminal_and_a_denied_paste_names_the_policy() {
    let server = ServerGuard::builder("clipboard")
        .isolated_home()
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .seed_command("exec /bin/sh")
        .start();

    // Outside a pane there is nobody to ask.
    let (code, _, stderr) = server.run(&["clipboard", "paste"]);
    assert_eq!(code, 2, "{stderr}");

    let mut client = PtyAttach::start(&server.socket, &[], (100, 30), &[]);
    client.await_painted(&["+ session", "$ "], WAIT);
    let phux = crate::runner::phux_bin();

    client.send(format!("printf hi | '{phux}' clipboard copy; echo copy-$?\r").as_bytes());
    client.await_painted(&["copy-0"], WAIT);
    let osc52 = b"\x1b]52;c;aGk=\x07";
    let copied = client.transcript();
    assert!(
        copied.windows(osc52.len()).any(|window| window == osc52),
        "{}",
        client.painted()
    );

    client.send(format!("'{phux}' clipboard paste; echo paste-$?\r").as_bytes());
    client.await_painted(&["defaults.clipboard-read is deny", "paste-1"], WAIT);
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn an_allowed_paste_prints_what_the_attached_terminal_answers() {
    let server = ServerGuard::builder("clipboard-paste")
        .isolated_home()
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .seed_command("exec /bin/sh")
        .start();
    let mut client = PtyAttach::start_with(&server.socket, &[], (100, 30), |config, _| {
        let dir = config.join("phux");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[defaults]\nclipboard-read = \"allow\"\n",
        )
        .unwrap();
    });
    client.await_painted(&["+ session", "$ "], WAIT);
    let phux = crate::runner::phux_bin();
    client.send(format!("echo got-$('{phux}' clipboard paste)-$?\r").as_bytes());
    let query = b"\x1b]52;c;?\x1b\\";
    let deadline = std::time::Instant::now() + WAIT;
    while !client.transcript().windows(query.len()).any(|w| w == query) {
        assert!(std::time::Instant::now() < deadline, "{}", client.painted());
        std::thread::sleep(Duration::from_millis(20));
    }
    client.send(b"\x1b]52;c;aGk=\x1b\\");
    client.await_painted(&["got-hi-0"], WAIT);
}
