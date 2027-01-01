//! `phux attach --rec`: the terminal shows what it shows without it, and
//! nothing that befalls the recording or the client takes it away.

use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_record::cast::{CastEvent, EventCode, read_cast};

use crate::common;

const DEADLINE: Duration = Duration::from_secs(20);
const SIZE: (u16, u16) = (100, 30);
const LEAVE: &str = "\x1b[?1049l";
const NOT_COMPLETE: &str = "the recording is not complete";

struct Recorded {
    client: common::PtyAttach,
    dir: tempfile::TempDir,
    server: common::ServerGuard,
}

impl Recorded {
    /// An attach that records, run by `shell` when there is something to set
    /// up in its process first.
    fn start(name: &str, shell: Option<&str>) -> Self {
        let server = common::ServerGuard::builder(name)
            .seed_command("exec /bin/sh")
            .start();
        let dir = tempfile::tempdir().expect("directory");
        let cast = dir.path().join("a.cast");
        let args = ["--rec", cast.to_str().expect("UTF-8 path")];
        let client = common::PtyAttach::start_with(
            &server.socket,
            &args,
            SIZE,
            |config, command| {
                let config = config.join("phux");
                std::fs::create_dir_all(&config).expect("config directory");
                let mark = "[keybindings.prefix-table]\n\"M\" = { action = \"rec-mark\", label = \"-here\" }\n";
                std::fs::write(config.join("config.toml"), mark).expect("write config");
                command.env("PHUX_REC_MARK_DIR", dir.path().join("marks"));
                if let Some(first) = shell {
                    let run = format!("{first}; exec \"$@\"");
                    let wrap = ["/bin/sh", "-c", &run, "sh"].map(std::ffi::OsString::from);
                    command.get_argv_mut().splice(0..0, wrap);
                }
            },
        );
        client.await_painted(&["+ session", "$"], DEADLINE);
        Self {
            client,
            dir,
            server,
        }
    }

    fn cast(&self) -> PathBuf {
        self.dir.path().join("a.cast")
    }

    /// Have the shell print `word`, which is not typed in one piece.
    fn types(&mut self, word: &str) {
        let line = format!("echo {}''{}\r", &word[..1], &word[1..]);
        self.client.send(line.as_bytes());
        self.client.await_painted(&[word], DEADLINE);
    }

    fn detach(&mut self) {
        self.client.send(b"\x01d");
        let status = self.client.wait_exit(DEADLINE);
        assert!(status.success(), "{}", self.client.painted());
        assert!(self.client.terminal_is_cooked());
    }

    /// The client that `phux` started for this attach.
    fn blood(&self) -> i32 {
        let listed = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,args="])
            .output()
            .expect("run ps");
        let socket = self.server.socket.to_str().expect("UTF-8 socket");
        let listed = String::from_utf8_lossy(&listed.stdout);
        listed
            .lines()
            .filter(|line| line.contains(socket) && line.contains("--recorded"))
            .find_map(|line| line.split_whitespace().next()?.parse().ok())
            .unwrap_or_else(|| panic!("no Blood client in:\n{listed}"))
    }
}

pub(crate) fn events(cast: &Path) -> Vec<CastEvent> {
    let file = std::fs::File::open(cast).expect("open cast");
    let (_, events) = read_cast(std::io::BufReader::new(file)).expect("a cast");
    events
}

pub(crate) fn output(cast: &Path) -> String {
    let events = events(cast);
    let output = events.iter().filter(|e| e.code == EventCode::Output);
    output.map(|event| event.data.as_str()).collect()
}

#[test]
fn a_word_that_comes_in_two_pieces_is_one_on_the_screen() {
    let pieces = b"\x1b[3;3HMPY\x1b[4;1H$\x1b[3;1HJU\x1b[4;2H";
    assert!(!common::strip_terminal_controls(pieces).contains("JUMPY"));
    assert!(common::screen_of(pieces, SIZE).contains("JUMPY"));
}

/// What the client had on the screen when it left.
fn drawn(kept: &str, size: (u16, u16)) -> String {
    let drawn = kept.rsplit_once(LEAVE).map_or(kept, |(drawn, _)| drawn);
    common::screen_of(drawn.as_bytes(), size)
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_recording_is_what_the_terminal_showed() {
    let mut attach = Recorded::start("rec-whole", None);
    attach.types("JUMPY");
    attach.client.resize(90, 25);
    attach.types("BRICK");
    attach.detach();
    let kept = output(&attach.cast());
    assert!(kept.contains(LEAVE), "{kept:?}");
    let screen = drawn(&kept, (90, 25));
    assert!(screen.contains("BRICK"), "{screen}");
    // The last of it may still be on its way through the terminal.
    common::await_value(
        "the terminal to have shown what was kept",
        DEADLINE,
        || String::from_utf8_lossy(&attach.client.transcript()).into_owned(),
        |shown| shown.contains(&kept),
    );
    let sizes = events(&attach.cast());
    let resized = sizes.iter().any(|event| event.data == "90x25");
    assert!(resized, "no new size in the recording");
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_key_marks_the_recording() {
    let mut attach = Recorded::start("rec-mark", None);
    attach.client.send(b"\x01M");
    // The mark is made by a program that Blood starts, and then found.
    std::thread::sleep(Duration::from_secs(2));
    attach.detach();
    let events = events(&attach.cast());
    let marks: Vec<_> = events
        .iter()
        .filter(|event| event.code == EventCode::Marker)
        .map(|event| event.data.as_str())
        .collect();
    assert_eq!(marks, ["-here"]);
}

/// A file that may not grow any more is what a full disk is to the recorder.
#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_full_disk_ends_the_recording_and_not_the_attach() {
    let mut attach = Recorded::start("rec-full", Some("trap '' XFSZ; ulimit -f 4"));
    for word in ["JUMPY", "BRICK", "WALTZ"] {
        attach.client.send(b"seq 2000\r");
        attach.types(word);
    }
    attach.detach();
    attach.client.await_painted(&[NOT_COMPLETE], DEADLINE);
    let said = attach.client.painted().matches(NOT_COMPLETE).count();
    assert_eq!(said, 1, "{}", attach.client.painted());
}

/// What this test's crashes left, whatever the profile of the build.
fn crash_record() -> String {
    let state = std::fs::read_dir(&common::isolated_xdg().state).expect("state directory");
    let files = state.map(|entry| entry.expect("entry").path().join("client-crash.log"));
    let mut found = files.filter_map(|file| std::fs::read_to_string(file).ok());
    found.next().unwrap_or_default()
}

/// The client is a process of its own.
#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_client_that_crashes_gives_the_terminal_back_and_keeps_its_recording() {
    for (signal, said) in [(libc::SIGSEGV, "signal 11"), (libc::SIGKILL, "signal 9")] {
        let mut attach = Recorded::start("rec-crash", None);
        attach.types("before");
        let client = u32::try_from(attach.blood()).expect("pid");
        common::signal(client, signal).expect("signal the client");
        let status = attach.client.wait_exit(DEADLINE);
        assert!(!status.success());
        attach
            .client
            .await_painted(&[said, "phux: wrote "], DEADLINE);
        assert!(attach.client.terminal_is_cooked());
        let shown = String::from_utf8_lossy(&attach.client.transcript()).into_owned();
        assert!(shown.contains(LEAVE), "after signal {signal}: {shown:?}");
        assert!(shown.contains("the record is in "), "{shown:?}");
        let record = crash_record();
        assert!(
            record.contains(&format!("was stopped by {said} (phux ")),
            "{record}"
        );
        // It is said in one line, and the rest is kept.
        if signal == libc::SIGSEGV {
            assert!(
                record.contains("\nblood crash: SIGSEGV") && record.contains("\n  #0 "),
                "{record}"
            );
            assert!(
                shown.contains(": blood crash: SIGSEGV") && !shown.contains("#0 "),
                "{shown:?}"
            );
        }
        let kept = output(&attach.cast());
        let screen = drawn(&kept, SIZE);
        assert!(screen.contains("before"), "{screen}");
        // What a crashing client writes on its way out goes through the pipe.
        if signal == libc::SIGSEGV {
            assert!(kept.contains(LEAVE), "{kept:?}");
        }
    }
}
