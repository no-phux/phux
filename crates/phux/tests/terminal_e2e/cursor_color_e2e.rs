//! A program's cursor colour (OSC 12) reaches the attached TUI's terminal
//! while its pane has focus; a reset (OSC 112) and a detach hand the host's
//! own colour back.

use std::time::{Duration, Instant};

use crate::common::{PtyAttach, ServerGuard};

const WAIT: Duration = Duration::from_secs(20);
const RED: &[u8] = b"\x1b]12;#ff0000\x07";
const RESET: &[u8] = b"\x1b]112\x07";

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
}

fn await_count(client: &PtyAttach, needle: &[u8], want: usize) {
    let deadline = Instant::now() + WAIT;
    while count(&client.transcript(), needle) < want {
        assert!(
            Instant::now() < deadline,
            "{needle:?}: {}",
            client.painted()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_program_cursor_colour_reaches_the_host_and_detach_resets_it() {
    let server = ServerGuard::builder("cursor-color")
        .isolated_home()
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .seed_command("exec /bin/sh")
        .start();
    let mut client = PtyAttach::start(&server.socket, &[], (100, 30), &[]);
    client.await_painted(&["+ session", "$ "], WAIT);
    // Nothing is written for a pane that never set one.
    assert_eq!(count(&client.transcript(), b"\x1b]112"), 0);
    assert_eq!(count(&client.transcript(), b"\x1b]12;"), 0);

    client.send(b"printf '\\033]12;#ff0000\\007'; echo set-$?\r");
    client.await_painted(&["set-0"], WAIT);
    await_count(&client, RED, 1);

    client.send(b"printf '\\033]112\\007'; echo reset-$?\r");
    client.await_painted(&["reset-0"], WAIT);
    await_count(&client, RESET, 1);

    client.send(b"printf '\\033]12;#ff0000\\007'; echo again-$?\r");
    client.await_painted(&["again-0"], WAIT);
    await_count(&client, RED, 2);

    let phux = crate::runner::phux_bin();
    client.send(format!("'{phux}' detach --yes\r").as_bytes());
    client.wait_exit(WAIT);
    let transcript = client.transcript();
    assert_eq!(count(&transcript, RED), 2);
    assert_eq!(
        count(&transcript, RESET),
        2,
        "detach resets the host's cursor"
    );
}
