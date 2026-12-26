//! An attach to a server elsewhere, over TLS on a link the test can break.

use crate::{common, listeners, paired};

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SESSION: &str = "work";
pub(crate) const DEADLINE: Duration = Duration::from_secs(20);
/// Longer than the client waits for a person who types on (`PAUSE_NS`).
const PAUSE: Duration = Duration::from_secs(1);
pub(crate) const SIZE: (u16, u16) = (120, 30);
const MISMATCH: &str = "fingerprint mismatch";
const REFUSED: &str = "refused the reconnect";
const REVOKED: &str = "detached: this connection's authorization was revoked";

/// A private server that takes WebSocket clients over TLS, each with a
/// token and a certificate, as on a routable address.
pub(crate) struct Far {
    inner: common::ServerGuard,
    addr: SocketAddr,
    enrolled: paired::Enrolled,
    token: String,
    token_id: String,
    fingerprint: String,
}

impl Far {
    pub(crate) fn start(prefix: &str) -> Self {
        let spawn = common::ServerGuard::builder(prefix)
            .seed_command("exec /bin/sh")
            .env("PHUX_WS_SECURE", "1")
            .isolated_home();
        let home = spawn.home();
        let config = home.root().join("config/phux/config.toml");
        std::fs::create_dir_all(home.root().join("config/phux")).expect("config directory");
        std::fs::write(&config, "[forward]\nagent = true\n").expect("write config");
        paired::write_paired_policy(&config);
        let enrolled = paired::enroll_client(home.root(), |args, stdin| {
            let mut command = common::phux_cmd(crate::runner::phux_bin());
            command.envs(home.env()).args(args);
            paired::output_with_stdin(command, stdin)
        });
        let inner = spawn.start_with(|cmd| {
            cmd.args(["--listen", listeners::LOOPBACK_ANY_PORT]);
        });
        let addr =
            listeners::bound_listener_addr(&inner.socket, listeners::RemoteListenerTransport::Wss);
        let pair = inner.json(&["pair", "--json"]);
        let text = |key: &str| {
            let value = pair[key].as_str();
            value
                .unwrap_or_else(|| panic!("no {key} in {pair}"))
                .to_owned()
        };
        Self {
            addr,
            enrolled,
            token: text("token"),
            token_id: text("credential_id"),
            fingerprint: text("cert_fingerprint"),
            inner,
        }
    }

    /// `phux attach` through `link`, with its temporary files in `tmp`.
    fn attach(&self, link: &Link, token: &str, pin: &str, tmp: &Path) -> common::PtyAttach {
        self.attach_with(link, token, pin, tmp, &[])
    }

    fn attach_with(
        &self,
        link: &Link,
        token: &str,
        pin: &str,
        tmp: &Path,
        more: &[&str],
    ) -> common::PtyAttach {
        let url = format!("wss://{}", link.addr);
        let mut args = vec![
            "--ws",
            &url,
            "--token",
            token,
            "--cert-fingerprint",
            pin,
            SESSION,
        ];
        args.extend(more);
        common::PtyAttach::start_dialing(&args, SIZE, |_, command| {
            for (key, value) in self.inner.isolated_home().env() {
                if key != "XDG_CONFIG_HOME" {
                    command.env(key, value);
                }
            }
            for (key, value) in self.enrolled.env() {
                command.env(key, value);
            }
            command.env("TMPDIR", tmp);
        })
    }

    fn attached(&self, link: &Link, tmp: &Path) -> common::PtyAttach {
        let mut client = self.attach(link, &self.token, &self.fingerprint, tmp);
        self.types(&mut client, "first");
        client
    }

    /// As [`Self::types`], for a client that is still on its way back. If keys
    /// were lost with the line, what follows them without a [`PAUSE`] is left
    /// out: the end of a command must not run without its start.
    fn types_again(&self, client: &mut common::PtyAttach, word: &str) {
        let line = format!("echo {}''{}\r", &word[..1], &word[1..]);
        let back = common::eventually(DEADLINE, || {
            assert!(client.is_running(), "{}", client.painted());
            std::thread::sleep(PAUSE);
            if self.screen().contains(word) {
                return true;
            }
            if !client.terminal_is_cooked() {
                client.send(line.as_bytes());
            }
            false
        });
        assert!(back, "never came back:\n{}", client.painted());
        client.await_painted(&[word], DEADLINE);
    }

    /// Take the token back. The server also tells a client that it is
    /// connected to.
    fn revoke(&self) {
        let revoked = common::phux_cmd(crate::runner::phux_bin())
            .envs(self.inner.isolated_home().env())
            .args(["pair", "revoke", &self.token_id])
            .output()
            .expect("run phux pair revoke");
        assert!(revoked.status.success(), "{revoked:?}");
    }

    fn screen(&self) -> String {
        self.inner
            .json(&["snapshot", "--json", SESSION])
            .to_string()
    }

    pub(crate) fn types(&self, client: &mut common::PtyAttach, word: &str) {
        types(&self.inner, client, word);
    }

    /// This server as a registered host of the client whose config is in `dir`.
    pub(crate) fn register(&self, dir: &Path, name: &str) {
        let token = dir.join("token");
        std::fs::write(&token, &self.token).expect("write token");
        let config = dir.join("phux/config.toml");
        std::fs::create_dir_all(dir.join("phux")).expect("config directory");
        let entry = format!(
            "[[remote]]\nname = {name:?}\nendpoint = \"wss://{}\"\ntoken-file = {:?}\n\
             cert-fingerprint = {:?}\n{}",
            self.addr,
            token.display().to_string(),
            self.fingerprint,
            self.enrolled.remote_lines(),
        );
        std::fs::write(config, format!("{KEYS}{entry}")).expect("write config");
    }
}

/// F5 goes to the other machine and F6 back.
const KEYS: &str = "[keybindings.global]\n\
    F5 = { action = \"switch-host\", host = \"mini\", name = \"work\" }\n\
    F6 = { action = \"switch-host\", host = \"local\", name = \"work\" }\n";

/// Have the shell of `server`'s pane print `word`. What is typed does not hold
/// it in one piece, so finding it means the shell ran it.
fn types(server: &common::ServerGuard, client: &mut common::PtyAttach, word: &str) {
    common::await_value(
        "a client that takes keys",
        DEADLINE,
        || {
            (
                client.is_running(),
                client.terminal_is_cooked(),
                client.painted(),
            )
        },
        |(running, cooked, painted)| *running && !cooked && painted.contains('$'),
    );
    client.send(format!("echo {}''{}\r", &word[..1], &word[1..]).as_bytes());
    let screen = || server.json(&["snapshot", "--json", SESSION]).to_string();
    common::await_value(word, DEADLINE, screen, |seen| seen.contains(word));
    client.await_painted(&[word], DEADLINE);
}

/// A TCP link to a server, which can be cut, go deaf and lead elsewhere or
/// nowhere.
struct Link {
    addr: SocketAddr,
    to: Arc<Mutex<Option<SocketAddr>>>,
    deaf: Arc<AtomicBool>,
    /// How many bytes it took from the client while it was deaf.
    swallowed: Arc<AtomicUsize>,
    open: Arc<Mutex<Vec<TcpStream>>>,
}

impl Link {
    fn to(server: SocketAddr) -> Self {
        let listener = TcpListener::bind(listeners::LOOPBACK_ANY_PORT).expect("bind link");
        let link = Self {
            addr: listener.local_addr().expect("link address"),
            to: Arc::new(Mutex::new(Some(server))),
            deaf: Arc::default(),
            swallowed: Arc::default(),
            open: Arc::default(),
        };
        let (to, open) = (link.to.clone(), link.open.clone());
        let (deaf, swallowed) = (link.deaf.clone(), link.swallowed.clone());
        std::thread::spawn(move || {
            while let Ok((near, _)) = listener.accept() {
                let to = *to.lock().expect("link target");
                let Some(Ok(far)) = to.map(TcpStream::connect) else {
                    continue;
                };
                let ends = [&near, &far].map(|end| end.try_clone().expect("clone link end"));
                open.lock().expect("open links").extend(ends);
                let back = [&far, &near].map(|end| end.try_clone().expect("clone link end"));
                carry(near, far, Some((deaf.clone(), swallowed.clone())));
                let [far, near] = back;
                carry(far, near, None);
            }
        });
        link
    }

    /// New connections go to `server`, and are closed at once without one.
    fn lead_to(&self, server: Option<SocketAddr>) {
        *self.to.lock().expect("link target") = server;
    }

    /// From now on nothing the client sends arrives. Returns once it has
    /// nothing more to say by itself.
    fn go_deaf(&self) {
        self.deaf.store(true, Ordering::SeqCst);
        let quiet = common::eventually(DEADLINE, || {
            let before = self.swallowed();
            std::thread::sleep(Duration::from_millis(200));
            self.swallowed() == before
        });
        assert!(quiet, "the client never stops talking");
    }

    fn swallowed(&self) -> usize {
        self.swallowed.load(Ordering::SeqCst)
    }

    /// Break every connection. The next one works again.
    fn cut(&self) {
        for end in self.open.lock().expect("open links").drain(..) {
            let _ = end.shutdown(Shutdown::Both);
        }
        self.deaf.store(false, Ordering::SeqCst);
    }
}

/// `ear` is whether the link is deaf in this direction, and what it swallowed.
fn carry(mut from: TcpStream, mut to: TcpStream, ear: Option<(Arc<AtomicBool>, Arc<AtomicUsize>)>) {
    std::thread::spawn(move || {
        let mut bytes = [0_u8; 16 * 1024];
        while let Ok(count @ 1..) = from.read(&mut bytes) {
            match &ear {
                Some((deaf, swallowed)) if deaf.load(Ordering::SeqCst) => {
                    swallowed.fetch_add(count, Ordering::SeqCst);
                }
                _ if to.write_all(&bytes[..count]).is_err() => break,
                _ => {}
            }
        }
        let _ = to.shutdown(Shutdown::Both);
    });
}

/// Short, since a Unix socket's path has to fit in it.
pub(crate) fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pf")
        .tempdir_in("/tmp")
        .expect("temporary directory")
}

pub(crate) fn with_blood() -> bool {
    std::env::var_os("PHUX_TEST_BLOOD_TUI").is_some()
}

pub(crate) fn left_in(tmp: &Path) -> usize {
    std::fs::read_dir(tmp).expect("read directory").count()
}

/// The attach ends by itself, long before its patience does, and says why.
pub(crate) fn ends_saying(client: &mut common::PtyAttach, reason: &str) {
    let status = client.wait_exit(DEADLINE);
    assert!(!status.success(), "{}", client.painted());
    client.await_painted(&[reason], DEADLINE);
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_broken_link_is_made_again_and_the_attach_leaves_nothing_behind() {
    let far = Far::start("far-again");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let mut client = far.attached(&link, tmp.path());
    link.cut();
    far.types_again(&mut client, "second");
    client.send(b"\x01d");
    let status = client.wait_exit(DEADLINE);
    assert!(status.success(), "{}", client.painted());
    assert_eq!(left_in(tmp.path()), 0);

    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        let mut client = far.attached(&link, tmp.path());
        client.signal(signal);
        client.wait_exit(DEADLINE);
        assert_eq!(left_in(tmp.path()), 0, "after signal {signal}");
    }
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_recording_goes_on_over_a_broken_link() {
    let far = Far::start("far-recorded");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let kept = tempfile::tempdir().expect("directory");
    let cast = kept.path().join("a.cast");
    let rec = ["--rec", cast.to_str().expect("UTF-8 path")];
    let mut client = far.attach_with(&link, &far.token, &far.fingerprint, tmp.path(), &rec);
    far.types(&mut client, "first");
    link.cut();
    far.types_again(&mut client, "second");
    client.send(b"\x01d");
    let status = client.wait_exit(DEADLINE);
    assert!(status.success(), "{}", client.painted());
    let output = crate::recorded_e2e::output(&cast);
    let at = |word: &str| output.find(word).unwrap_or_else(|| panic!("no {word}"));
    assert!(at("first") < at("second"));
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn keys_lost_with_the_link_are_reported_and_not_sent_again() {
    let far = Far::start("far-lost");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let mut client = far.attached(&link, tmp.path());
    link.go_deaf();
    let before = link.swallowed();
    client.send(b"echo l''ost\r");
    let sent = common::eventually(DEADLINE, || link.swallowed() > before);
    assert!(sent, "never sent the keys:\n{}", client.painted());
    link.cut();
    // The built-in client does not say that they are lost.
    if with_blood() {
        let lost = "Keys typed as the link dropped didn't reach the pane.";
        // Whoever types on without a pause is told, and nothing of it arrives.
        let said = common::eventually(DEADLINE, || {
            client.send(b"x");
            std::thread::sleep(Duration::from_millis(100));
            client.painted().contains(lost)
        });
        assert!(said, "nothing is said:\n{}", client.painted());
        client.send(b"\recho un''paused\r");
    }
    far.types_again(&mut client, "after");
    let screen = far.screen();
    assert!(!screen.contains("l''ost"), "sent again: {screen}");
    assert!(!screen.contains("un''paused"), "ran on: {screen}");
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_revoked_token_ends_the_reconnect_at_once() {
    let far = Far::start("far-revoked");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let mut client = far.attached(&link, tmp.path());
    // Off the server while the token goes: one that is connected is told.
    link.lead_to(None);
    link.cut();
    far.revoke();
    link.lead_to(Some(far.addr));
    ends_saying(&mut client, REFUSED);
    assert_eq!(left_in(tmp.path()), 0);
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_token_revoked_while_attached_ends_the_attach_and_says_so() {
    let far = Far::start("far-withdrawn");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let mut client = far.attached(&link, tmp.path());
    far.revoke();
    let status = client.wait_exit(DEADLINE);
    client.await_painted(&[REVOKED], DEADLINE);
    // The server ended it in order, so it is a detach and no failure.
    assert!(status.success(), "{}", client.painted());
    assert_eq!(left_in(tmp.path()), 0);
}

#[test]
#[ignore = "spawns real servers and an attached PTY client; run in the e2e lane"]
fn another_certificate_ends_the_reconnect_at_once() {
    let far = Far::start("far-changed");
    let other = Far::start("far-other");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let mut client = far.attached(&link, tmp.path());
    link.lead_to(Some(other.addr));
    link.cut();
    ends_saying(&mut client, MISMATCH);
    assert_eq!(left_in(tmp.path()), 0);
}

#[test]
#[ignore = "spawns a real server and PTY clients; run in the e2e lane"]
fn a_wrong_token_or_certificate_never_attaches() {
    let far = Far::start("far-wrong");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let wrong = "ab".repeat(32);
    let mut client = far.attach(&link, &wrong, &far.fingerprint, tmp.path());
    ends_saying(&mut client, "401");
    let mut client = far.attach(&link, &far.token, &wrong, tmp.path());
    ends_saying(&mut client, MISMATCH);
    assert_eq!(left_in(tmp.path()), 0);
}

#[test]
#[ignore = "spawns real servers and an attached PTY client; run in the e2e lane"]
fn a_key_goes_to_a_session_of_another_machine_and_back() {
    let far = Far::start("far-there");
    let near = common::ServerGuard::builder("far-here")
        .seed_command("exec /bin/sh")
        .isolated_home()
        .start_with(|_| {});
    let tmp = tmp();
    let mut client =
        common::PtyAttach::start_with(&near.socket, &[SESSION], SIZE, |dir, command| {
            far.register(dir, "mini");
            for (key, value) in near.isolated_home().env() {
                if key != "XDG_CONFIG_HOME" {
                    command.env(key, value);
                }
            }
            command.env("PHUX_SOCKET", &near.socket);
            command.env("TMPDIR", tmp.path());
        });
    types(&near, &mut client, "here");
    // Sent again while the client that is to take it is still starting.
    let go =
        |client: &mut common::PtyAttach, key: &[u8], server: &common::ServerGuard, word: &str| {
            client.send(key);
            let line = format!("echo {}''{}\r", &word[..1], &word[1..]);
            let there = common::eventually(DEADLINE, || {
                assert!(client.is_running(), "{}", client.painted());
                std::thread::sleep(Duration::from_millis(500));
                if !client.terminal_is_cooked() {
                    client.send(line.as_bytes());
                }
                let screen = server.json(&["snapshot", "--json", SESSION]).to_string();
                screen.contains(word)
            });
            assert!(there, "never got there:\n{}", client.painted());
            client.await_painted(&[word], DEADLINE);
        };
    go(&mut client, b"\x1b[15~", &far.inner, "there");
    go(&mut client, b"\x1b[17~", &near, "home");
    client.send(b"\x01d");
    assert!(client.wait_exit(DEADLINE).success(), "{}", client.painted());
    assert_eq!(left_in(tmp.path()), 0);
    let state = near.isolated_home().root().join("state");
    let left = format!(
        "{:?}",
        std::process::Command::new("find").arg(state).output()
    );
    assert!(!left.contains("switch-"), "{left}");
}

#[test]
#[ignore = "spawns a real server and PTY clients; run in the e2e lane"]
fn an_attach_works_after_one_that_was_killed() {
    let far = Far::start("far-killed");
    let (link, tmp) = (Link::to(far.addr), tmp());
    let client = far.attached(&link, tmp.path());
    client.signal(libc::SIGKILL);
    // The Blood client is a process of its own, and ends with its launcher.
    // The built-in one is that process, and leaves the terminal as it was.
    // macOS takes the terminal from everyone when the process that led its
    // session dies, which is the launcher here and the shell elsewhere.
    if with_blood() && !cfg!(target_os = "macos") {
        common::await_value(
            "the terminal to be given back",
            DEADLINE,
            || (client.terminal_is_cooked(), client.painted()),
            |(cooked, _)| *cooked,
        );
    }
    let left = left_in(tmp.path());
    let mut again = far.attached(&link, tmp.path());
    again.send(b"\x01d");
    assert!(again.wait_exit(DEADLINE).success(), "{}", again.painted());
    assert_eq!(left_in(tmp.path()), left);
}
