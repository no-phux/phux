//! A popup whose command ends at once: its exit reaches the client before the
//! reply that names its terminal, and still settles the box.

use std::time::Duration;

use crate::common;

const DEADLINE: Duration = Duration::from_secs(20);
/// Long enough for a box to open and close, also with the slow disk of
/// `just server-judge --late`.
fn settle() {
    let is_late = std::env::var_os("PHUX_TEST_STORE_WAIT_MS").is_some();
    std::thread::sleep(Duration::from_secs(if is_late { 5 } else { 1 }));
}

const CONFIG: &str = r#"
[keybindings.global]
"F2" = { action = "popup", command = "exit 7" }
"F3" = { action = "popup", command = "true" }
"#;

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_popup_that_ends_at_once_shows_its_failure_and_lets_go_of_the_keys() {
    let server = common::ServerGuard::builder("popup")
        .seed_command("exec /bin/sh")
        .start();
    let mut client = common::PtyAttach::start_with(&server.socket, &[], (100, 30), |config, _| {
        let phux = config.join("phux");
        std::fs::create_dir_all(&phux).unwrap();
        std::fs::write(phux.join("config.toml"), CONFIG).unwrap();
    });
    client.await_painted(&["+ session", "$"], DEADLINE);

    client.send(b"\x1bOQ");
    client.await_painted(&["exited 7", "any key"], DEADLINE);
    client.send(b"q");
    settle();
    client.send(b"echo back-$((1+1))\r");
    client.await_painted(&["back-2"], DEADLINE);

    // Success leaves nothing to dismiss.
    client.send(b"\x1bOR");
    settle();
    client.send(b"echo again-$((1+1))\r");
    client.await_painted(&["again-2"], DEADLINE);
}
