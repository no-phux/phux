//! A pane whose engine fails keeps its program and its input, says what happened, and comes back.
//! Only Blood's engine survives its own fault, and fails on request for this test.

use crate::common;

use std::time::Duration;

use common::ServerGuard;

/// Counts its size changes, echoes its input, and fails the engine on demand. The filler is what a
/// read of the history finds packed.
const PROGRAM: &str = r#"
n=0
trap 'n=$((n+1)); echo "size $n $(stty size)"' WINCH
i=0; while [ $i -lt 6000 ]; do echo "filler $i"; i=$((i+1)); done
echo "pid $$"
while :; do
  if read -r line; then
    case $line in
      fault*) printf '\033]7;%s\033\\' "$line"; echo armed ;;
      *) echo "got $line" ;;
    esac
  fi
done
"#;

fn screen(server: &ServerGuard) -> String {
    server.success(&["snapshot", "work"])
}

fn say(server: &ServerGuard, line: &str) {
    server.success(&["send-keys", "work", line, "Enter"]);
}

fn pid(screen: &str) -> Option<u32> {
    let pid = screen.lines().find_map(|line| line.strip_prefix("pid "))?;
    pid.trim().parse().ok()
}

/// Fail the engine at `fault` by `provoke`, and see the pane live on.
fn survives(fault: &str, provoke: impl Fn(&ServerGuard)) {
    if option_env!("GHOSTTY_DIR").is_none() {
        return; // libghostty cannot fail on request
    }
    let script = tempfile::NamedTempFile::new().expect("script");
    std::fs::write(script.path(), PROGRAM).expect("write script");
    let log = tempfile::NamedTempFile::new().expect("log");
    let server = ServerGuard::builder("fault")
        .env("SHELL", "/bin/sh")
        .env("PHUX_TEST_ENGINE_FAULT", "1")
        .env("PHUX_LOG", log.path())
        .seed_command(format!("sh {}", script.path().display()))
        .start();
    let wait = |what: &str| {
        let seen = common::eventually(Duration::from_secs(30), || screen(&server).contains(what));
        assert!(seen, "{fault}: no {what:?} in {}", screen(&server));
    };
    wait("pid ");
    let before = screen(&server);
    say(&server, &format!("fault {fault}"));
    provoke(&server);
    wait("size 2 ");
    let after = screen(&server);
    assert!(after.contains("terminal engine failed"), "{fault}: {after}");
    say(&server, "hello");
    wait("got hello");
    let log = std::fs::read_to_string(log.path()).expect("read log");
    let named = log
        .lines()
        .any(|line| line.contains(&format!("{fault} ")) && line.contains("trap"));
    assert!(named, "{fault}: the log names the call: {log}");
    assert!(
        !log.contains("hello"),
        "{fault}: the log holds no text of the person's"
    );
    let child = pid(&before).expect("pid");
    assert!(
        common::process_exists(child),
        "{fault}: the program {child} runs"
    );
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_write() {
    survives("write", |server| say(server, "more"));
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_resize() {
    survives("resize", |server| {
        server.success(&["resize", "work", "100x30"]);
    });
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_read_of_history() {
    survives("format", |server| {
        server.run(&["snapshot", "--scrollback", "0", "work"]);
    });
}
