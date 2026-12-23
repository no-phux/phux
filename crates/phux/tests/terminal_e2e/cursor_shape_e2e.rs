//! The outer terminal's own cursor is handed on when a client starts another.

use std::time::{Duration, Instant};

use crate::common;

const DEADLINE: Duration = Duration::from_secs(20);
const ASK_SHAPE: &[u8] = b"\x1bP$q q\x1b\\";
const CONFIG: &str = r#"
[keybindings.global]
"F2" = { action = "switch-host", host = "local", name = "other" }
"#;

fn asked_at(client: &common::PtyAttach) -> Vec<usize> {
    let written = client.transcript();
    let parts = written.windows(ASK_SHAPE.len()).enumerate();
    parts
        .filter(|(_, part)| *part == ASK_SHAPE)
        .map(|(at, _)| at)
        .collect()
}

/// The next client asks again. It must not take the shape of a pane's cursor
/// for the terminal's.
#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_switch_of_machine_hands_on_the_terminals_own_cursor() {
    let server = common::ServerGuard::builder("cursor-shape")
        .seed_command(r"printf '\033[3 qready'; exec cat")
        .start();
    let (made, _, why) = server.run(&["new", "--json", "-s", "other", "--", "/bin/cat"]);
    assert_eq!(made, 0, "{why}");
    let mut client =
        common::PtyAttach::start_with(&server.socket, &[], (100, 30), |config, cmd| {
            let phux = config.join("phux");
            std::fs::create_dir_all(&phux).unwrap();
            std::fs::write(phux.join("config.toml"), CONFIG).unwrap();
            // Where `local` is, and never the server of whoever runs this.
            cmd.env("PHUX_SOCKET", &server.socket);
            cmd.env("XDG_RUNTIME_DIR", config);
        });
    client.await_painted(&["+ session", "ready"], DEADLINE);
    client.send(b"\x1bP1$r5 q\x1b\\");
    client.send(b"\r");
    std::thread::sleep(Duration::from_millis(500));

    client.send(b"\x1bOQ");
    let deadline = Instant::now() + DEADLINE;
    while asked_at(&client).len() < 2 {
        assert!(Instant::now() < deadline, "the next client never asked");
        std::thread::sleep(Duration::from_millis(5));
    }
    let written = client.transcript();
    let before = String::from_utf8_lossy(&written[..asked_at(&client)[1]]).into_owned();
    let last = before.rfind(" q").expect("a shape before the question");
    assert!(
        before[..last].ends_with("\x1b[5"),
        "{:?}",
        &before[last - 4..]
    );
}
