//! `phux`, as a person or a script runs it.

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::server::{SOON, Server, built, until};

/// What a verb said.
#[derive(Debug)]
pub struct Said {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Said {
    pub fn of(output: Output) -> Self {
        Self {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }

    #[track_caller]
    pub fn ok(&self) {
        assert_eq!(self.code, Some(0), "{self:?}");
    }

    #[track_caller]
    pub fn json(&self) -> Value {
        assert_eq!(self.code, Some(0), "{self:?}");
        serde_json::from_str(&self.out).unwrap()
    }

    /// The code of its error, and what the server called it.
    #[track_caller]
    pub fn refusal(&self) -> (String, Option<String>) {
        assert_ne!(self.code, Some(0), "{self:?}");
        assert_eq!(self.out, "", "a refusal has nothing on stdout");
        let error: Value = serde_json::from_str(self.err.trim()).expect(&self.err);
        let word = |name: &str| error["error"][name].as_str().map(str::to_owned);
        (word("code").unwrap(), word("cause_code"))
    }
}

/// Run `phux` with these arguments against a server.
pub fn phux(server: &Server, args: &[&str]) -> Said {
    phux_at(server.home.path(), &server.socket(), args)
}

/// The same against whatever serves there, for the person whose home that is.
pub fn phux_at(home: &Path, socket: &Path, args: &[&str]) -> Said {
    let ran = starts(phux_command(home, socket).args(args)).and_then(Child::wait_with_output);
    Said::of(ran.unwrap())
}

/// Start a program whose words are read. One at a time: macOS makes a pipe first and only then
/// says that no program inherits it. One that another thread starts in between has it too, and
/// whoever reads the words of the first one waits until both have ended.
pub fn starts(command: &mut Command) -> std::io::Result<Child> {
    static ALONE: Mutex<()> = Mutex::new(());
    let piped = command.stdin(Stdio::null()).stdout(Stdio::piped());
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    piped.stderr(Stdio::piped()).spawn()
}

/// It, with nothing of whoever runs the test.
pub fn phux_command(home: &Path, socket: &Path) -> Command {
    let mut command = Command::new(built("phux"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .env("SHELL", "/bin/sh")
        // It listens where the test says and nowhere else.
        .env("PHUX_NO_AUTO_LISTEN", "1")
        .env("PHUX_SOCKET", socket)
        .env("PHUX_REC_MARK_DIR", home.join("marks"))
        .current_dir(home);
    // `just server-judge --late`: what many clients ask at once takes its time.
    if std::env::var_os("PHUX_TEST_STORE_WAIT_MS").is_some() {
        command.env("PHUX_TIMEOUT", "90");
    }
    command
}

/// A session with one program in it, and that one's number.
pub fn with(server: &Server, name: &str, program: &[&str]) -> String {
    let args = [&["new", "--json", "-s", name, "--"], program].concat();
    let made = phux(server, &args).json();
    assert_eq!(made["session"], name);
    format!("@{}", made["terminal_id"])
}

/// Waits until the block shows that. If it never does, the failure has what it shows.
pub fn shows(server: &Server, target: &str, text: &str) {
    let end = Instant::now() + SOON;
    loop {
        let said = phux(server, &["snapshot", target]).out;
        if said.contains(text) {
            return;
        }
        assert!(Instant::now() < end, "never: {text}\n{said}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A shell that phux knows as an agent, by the name it is started by. A link,
/// since macOS kills a copy of its own programs. A script for it ends with `:`,
/// since many shells become the last command and lose the name.
pub fn claude(server: &Server) -> String {
    claude_in(server.home.path())
}

pub fn claude_in(home: &Path) -> String {
    let at = home.join("claude");
    std::os::unix::fs::symlink("/bin/sh", &at).unwrap();
    at.to_str().unwrap().to_owned()
}

#[test]
fn what_is_opened_is_listed() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let beside = phux(
        &server,
        &[
            "spawn", "--json", "--target", "work", "--split", "vertical", "--", "cat",
        ],
    );
    let beside = beside.json();
    let own_tab = phux(&server, &["spawn", "--session", "work", "--", "cat"]);
    assert_eq!(own_tab.code, Some(0), "{own_tab:?}");
    let second = format!("@{}", beside["terminal_id"]);

    let all = phux(&server, &["ls", "--json"]).json();
    let sessions = all["sessions"].as_array().unwrap();
    let work = sessions.iter().find(|session| session["name"] == "work");
    let work = work.unwrap();
    assert_eq!((&work["windows"], &work["members"]), (&2.into(), &3.into()));
    let blocks = all["blocks"].as_array().unwrap();
    let ats: Vec<_> = blocks
        .iter()
        .filter_map(|block| block["at"].as_str())
        .collect();
    assert_eq!(ats, [&*first, &*second, own_tab.out.trim()]);
    let tab = |at: usize| &blocks[at]["place"]["tab"];
    assert_eq!(tab(0), tab(1), "beside it");
    assert_ne!(tab(0), tab(2), "in a tab of its own");

    let names = phux(&server, &["ls", "-q", "work"]);
    assert_eq!(names.out.lines().collect::<Vec<_>>(), ats);
}

/// All keys of one call are one input, and a retry of the program's own does
/// not come into it.
#[test]
fn keys_go_in_and_the_screen_is_read() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let sent = phux(&server, &["send-keys", "--json", "work", "a word", "Enter"]);
    let sent = sent.json();
    assert_eq!((&sent["pane"], &sent["events"]), (&at.into(), &7.into()));
    shows(&server, "work", "a word\na word");
    let screen = phux(&server, &["snapshot", "--json", "work"]).json();
    assert!(screen["lines"].is_array(), "{screen}");
}

/// Inside a block, `self` and `.` are that block, also for what its program
/// starts, and what is opened from there goes to its session.
#[test]
fn a_program_is_known_by_the_block_it_runs_in() {
    let server = Server::new();
    let phux_path = built("phux").into_string().unwrap();
    let script = format!(
        "( {phux_path} snapshot --json . > self 2>&1; \
         {phux_path} spawn -- cat > opened 2>&1; echo over > done ) & wait; exec cat"
    );
    let _other = with(&server, "other", &["cat"]);
    with(&server, "work", &["/bin/sh", "-c", &script]);
    let read = |name: &str| std::fs::read_to_string(server.home.path().join(name)).ok();
    until("it is done", || read("done"));
    assert!(serde_json::from_str::<Value>(&read("self").unwrap()).is_ok());
    let opened = read("opened").unwrap();
    let listed = phux(&server, &["ls", "--json", "work"]).json();
    let blocks = listed["blocks"].as_array().unwrap();
    let opened = blocks.iter().find(|block| block["at"] == opened.trim());
    let opened = opened.expect("it is in that session");
    assert_eq!(opened["started_by"]["evidence"], "same_session");
    assert_eq!(opened["started_by"]["block"]["block"], blocks[0]["id"]);
}

#[test]
fn a_refusal_says_why() {
    let server = Server::new();
    let none = phux(&server, &["snapshot", "--json", "@99"]).refusal();
    assert_eq!(none, ("no_such_target".into(), Some("not_found".into())));
    let own = phux(&server, &["snapshot", "--json", "."]).refusal();
    assert_eq!(own.0, "caller_unknown", "nobody runs this in a block");
    let old = phux(&server, &["snapshot", "--json", "work:0.0"]).refusal();
    assert_eq!(old.0, "invalid_selector");

    with(&server, "work", &["cat"]);
    let again = phux(&server, &["new", "--json", "-s", "work"]).refusal();
    assert_eq!(again.0, "session_exists");
    phux(
        &server,
        &["spawn", "--json", "--session", "work", "--", "cat"],
    )
    .json();
    let which = phux(&server, &["snapshot", "--json", "work"]).refusal();
    assert_eq!(which.0, "ambiguous_target", "nobody looks at either");
}

/// Whoever only asks starts nothing.
#[test]
fn a_question_starts_no_server() {
    let mut server = Server::new();
    assert!(server.end().success());
    assert_eq!(phux(&server, &["ls", "--json"]).refusal().0, "no_server");
    assert!(!server.socket().exists());
}

/// The socket that an attach to another computer opens is no place for a server
/// of this one, also when the attach is over.
#[test]
fn a_way_to_another_computer_starts_no_server() {
    let home = tempfile::tempdir().unwrap();
    let way = home.path().join("phux2.sock");
    let said = phux_command(home.path(), &way)
        .env("PHUX_WAY", &way)
        // Should it start one after all, that one does not stay.
        .env("PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE", "1")
        .args(["new", "--json", "-s", "work"])
        .output()
        .unwrap();
    assert!(!said.status.success(), "{said:?}");
    assert!(!way.exists(), "a server was started: {said:?}");
}

/// A request with a name is done once.
#[test]
fn asking_again_with_the_same_key_makes_nothing() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let key = "0123456789abcdef0123456789abcdef";
    let ask = [
        "spawn",
        "--json",
        "--session",
        "work",
        "--idempotency-key",
        key,
        "--",
        "cat",
    ];
    let first = phux(&server, &ask).json();
    let again = phux(&server, &ask).json();
    assert_eq!(first["terminal_id"], again["terminal_id"]);
    // Published integrations refuse an answer without it.
    assert!(
        first
            .get("satellite")
            .is_some_and(serde_json::Value::is_null)
    );
    assert_eq!(again["replayed"], true);
}

/// Said as on 1.x, so that a script waits for no program that never ran.
#[test]
fn what_could_not_be_made_is_refused() {
    let server = Server::new();
    let made = |args: &[&str]| phux(&server, args).refusal().0;
    let new = ["new", "--json", "-s", "work", "--"];
    assert_eq!(made(&[&new[..], &["/no/such"]].concat()), "spawn_failed");
    assert_eq!(made(&[&new[..], &["cat"]].concat()), "session_exists");
    let spawn = ["spawn", "--json", "--session", "work", "--", "/no/such"];
    assert_eq!(made(&spawn), "spawn_failed");
}

/// Without a target it is what a client shows, or the only block there is.
#[test]
fn a_verb_without_a_target_takes_what_is_shown() {
    let server = Server::new();
    with(&server, "one", &["cat"]);
    let at = with(&server, "other", &["sh", "-c", "echo other; exec cat"]);
    let which = phux(&server, &["snapshot", "--json"]).refusal();
    assert_eq!(which.0, "ambiguous_target");
    phux(&server, &["kill", "--yes", "one"]);
    shows(&server, &at, "other");
    let screen = phux(&server, &["snapshot"]);
    assert!(screen.out.contains("other"), "{screen:?}");
    let waited = phux(&server, &["wait", "--until", "other", "--timeout", "5s"]);
    assert_eq!(waited.code, Some(0), "{waited:?}");
}

/// `PHUX_TERMINAL_ID`, by which a program and its hooks name their own pane.
#[test]
fn a_program_knows_its_own_block() {
    let server = Server::new();
    let at = with(
        &server,
        "work",
        &["sh", "-c", "echo [@$PHUX_TERMINAL_ID]; cat"],
    );
    until("its own name", || {
        let shown = phux(&server, &["snapshot", &at]).out;
        shown.contains(&format!("[{at}]")).then_some(())
    });
}
