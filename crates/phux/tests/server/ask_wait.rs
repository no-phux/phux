//! Whoever asks reads the answer: `phux ask --wait`, `--result` and
//! `--for-program`.

use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use serde_json::Value;

use crate::box_there::Any;
use crate::cli::{Said, claude, phux, phux_command, shows, with};
use crate::cli_asks::{answer, asks_in, open_in};
use crate::client::Client;
use crate::server::{Server, until, until_within};

fn waits(server: &Server, args: &[&str]) -> Child {
    let mut command = phux_command(server.home.path(), &server.socket());
    command.args(["ask", "--wait", "--id", "go"]).args(args);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().unwrap()
}

fn ended(child: Child) -> Said {
    let done = child.wait_with_output().unwrap();
    Said {
        code: done.status.code(),
        out: String::from_utf8(done.stdout).unwrap(),
        err: String::from_utf8(done.stderr).unwrap(),
    }
}

/// The one who asks is also there after the server was replaced, and the
/// terminal gets nothing.
#[test]
fn an_answer_goes_to_whoever_waits() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    for json in [false, true] {
        let args = [&at, "Go?"];
        let args = [&["--json"][usize::from(!json)..], &args].concat();
        let child = waits(&server, &args);
        asks_in(&server, &at);
        phux(&server, &["upgrade", "--json"]).ok();
        answer(&server, &at, "go", "certainly").ok();
        let said = ended(child);
        if json {
            let said = said.json();
            assert_eq!(said["answer"], "certainly");
            assert_eq!(said["event"], "asked");
        } else {
            assert_eq!(said.out, "certainly\n", "{said:?}");
        }
    }
    let kept = phux(&server, &["ask", "--result", "go", "--json", &at]).json();
    assert_eq!(kept["answer"], "certainly");
    phux(&server, &["send-keys", &at, "last words", "Enter"]).ok();
    shows(&server, &at, "last words");
    let screen = phux(&server, &["snapshot", &at]).out;
    assert!(!screen.contains("certainly"), "{screen}");
}

/// A question of any length is there whole, and whoever answers is told how.
#[test]
fn a_question_and_its_answer_are_told_whole() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let long = format!("{}\nDrop them?", "Tables. ".repeat(50));
    for (say, answer, source) in [
        (&["--choice", "2"][..], "no", "choice"),
        (&["--text", "yes"], "yes", "text"),
        (
            &["--allow-unlisted", "--text", "later"],
            "later",
            "unlisted",
        ),
    ] {
        let suggested = ["--suggest", "yes", "--suggest", "no"];
        let ask = [&["ask", "--id", "go"], &suggested[..], &[&at, &long]].concat();
        phux(&server, &ask).ok();
        let open = open_in(&server, &at);
        assert!(open["question"].as_str().unwrap().ends_with('…'), "{open}");
        assert_eq!(open["body"], long.as_str());
        let args = ["agent", "answer", "--json", "--id", "go"];
        let told = phux(&server, &[&args[..], say, &[&at]].concat()).json();
        assert_eq!(told["answer"], answer);
        assert_eq!(told["source"], source);
        assert_eq!(told["delivered"], true);
    }
}

#[test]
fn a_question_without_an_answer_says_what_became_of_it() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let result = ["ask", "--result", "go", &at];
    let none = phux(&server, &result);
    assert_ne!(none.code, Some(0), "{none:?}");
    assert!(none.err.contains("no such question"), "{none:?}");

    let late = ended(waits(&server, &["--timeout", "1", &at, "Go?"]));
    assert_eq!(late.code, Some(124), "{late:?}");
    let read = format!("phux ask --result go {at}");
    assert!(late.err.contains(&read), "{late:?}");
    assert_eq!(open_in(&server, &at)["id"], "go", "it stays open");
    let open = phux(&server, &result);
    assert_eq!(open.code, Some(1), "{open:?}");
    assert!(open.err.contains("nobody has answered it yet"), "{open:?}");

    // The same name again, and the person at it changes its mind.
    let child = waits(&server, &[&at, "Really?"]);
    until("the new question", || {
        (open_in(&server, &at)["question"] == "Really?").then_some(())
    });
    send(&child, Signal::SIGINT);
    let back = ended(child);
    assert_eq!(back.code, Some(1), "{back:?}");
    assert!(back.err.contains("taken back"), "{back:?}");
    assert_eq!(open_in(&server, &at), Value::Null);
}

/// The way to another computer hears the signals too, and must not end the
/// command before it took its question back.
#[test]
fn a_question_on_another_computer_is_taken_back_as_one_here() {
    // phux in Rust does not do it yet.
    if std::env::var_os("PHUX_TEST_SERVER").is_none() {
        return;
    }
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let open = || {
        let listed = far.does(&["agent", "questions", "@1"]);
        serde_json::from_str::<Value>(&listed).unwrap()["questions"][0]["question"].clone()
    };
    let mut signals = vec![Signal::SIGINT, Signal::SIGTERM];
    // Whoever runs the tests under `nohup` has it ignored here too.
    if !phux_resource::proc_query::ignores(Signal::SIGHUP as i32) {
        signals.push(Signal::SIGHUP);
    }
    for signal in signals {
        let question = format!("{signal}?");
        let mut command = near.command(&["ask", "--wait", "--id", "go", "box/@1", &question]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command.spawn().unwrap();
        until("the question", || {
            (open() == question.as_str()).then_some(())
        });
        send(&child, signal);
        let back = ended(child);
        assert_eq!(back.code, Some(1), "{signal}: {back:?}");
        assert!(back.err.contains("taken back"), "{signal}: {back:?}");
        assert_eq!(open(), Value::Null, "{signal}");
    }
}

fn send(child: &Child, signal: Signal) {
    let pid = nix::unistd::Pid::from_raw(i32::try_from(child.id()).unwrap());
    nix::sys::signal::kill(pid, signal).unwrap();
}

/// Asked from outside about a shell at its prompt, it is a question for as long
/// as its command waits, and not for longer, however that ended.
#[test]
fn a_question_about_an_idle_shell_lasts_as_long_as_its_command() {
    let server = Server::new();
    let shell = |session: &str| with(&server, session, &["sh"]);
    let (waited, killed, stopped) = (shell("waited"), shell("killed"), shell("stopped"));
    let [stays, dies, ends] = [&waited, &killed, &stopped].map(|at| {
        let child = waits(&server, &[at, "Go?"]);
        asks_in(&server, at);
        child
    });
    send(&ends, Signal::SIGTERM);
    let back = ended(ends);
    assert!(back.err.contains("taken back"), "{back:?}");
    assert_eq!(open_in(&server, &stopped), Value::Null);

    send(&dies, Signal::SIGKILL);
    assert_eq!(ended(dies).code, None);
    until_within(Duration::from_secs(60), "it is taken back", || {
        (open_in(&server, &killed) == Value::Null).then_some(())
    });
    // This one was asked earlier, and says again and again that it waits.
    assert_eq!(open_in(&server, &waited)["id"], "go");
    answer(&server, &waited, "go", "certainly").ok();
    assert_eq!(ended(stays).out, "certainly\n");
}

/// The way to another computer hears the signals too, and must not end the
/// command before it took its question back.
#[test]
fn a_question_on_another_computer_is_taken_back_as_one_here() {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let open = || {
        let listed = far.does(&["agent", "questions", "@1"]);
        serde_json::from_str::<Value>(&listed).unwrap()["questions"][0]["question"].clone()
    };
    let mut signals = vec![Signal::SIGINT, Signal::SIGTERM];
    // Whoever runs the tests under `nohup` has it ignored here too.
    if !phux_resource::proc_query::ignores(Signal::SIGHUP as i32) {
        signals.push(Signal::SIGHUP);
    }
    for signal in signals {
        let question = format!("{signal}?");
        let mut command = near.command(&["ask", "--wait", "--id", "go", "box/@1", &question]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command.spawn().unwrap();
        until("the question", || {
            (open() == question.as_str()).then_some(())
        });
        send(&child, signal);
        let back = ended(child);
        assert_eq!(back.code, Some(1), "{signal}: {back:?}");
        assert!(back.err.contains("taken back"), "{signal}: {back:?}");
        assert_eq!(open(), Value::Null, "{signal}");
    }
}

/// It did not ask, so the question is not its own to take back.
#[test]
fn whoever_only_waits_for_an_answer_leaves_the_question_when_stopped() {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    far.does(&["ask", "--id", "go", "@1", "Go?"]);
    let mut signals = vec![Signal::SIGTERM];
    // Whoever runs the tests under `nohup` has it ignored here too.
    if !phux_resource::proc_query::ignores(Signal::SIGHUP as i32) {
        signals.push(Signal::SIGHUP);
    }
    for signal in signals {
        for (asks, at) in [(&far, "@1"), (&near, "box/@1")] {
            let mut command = asks.command(&["ask", "--result", "go", "--wait", at]);
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            let child = command.spawn().unwrap();
            // Nobody else sees when it has begun to wait.
            let began = Instant::now();
            until("it waits", || {
                (began.elapsed() > Duration::from_secs(2)).then_some(())
            });
            send(&child, signal);
            let said = ended(child);
            assert_ne!(said.code, Some(0), "{signal} {at}: {said:?}");
            let listed = far.does(&["agent", "questions", "@1"]);
            assert!(listed.contains("Go?"), "{signal} {at}: {listed}");
        }
    }
}

/// A socket of a server that says nothing more once it was told `last`, though
/// it hears all.
fn silent_after(server: &Server, last: &'static str) -> PathBuf {
    let (at, real) = (server.home.path().join("quiet.sock"), server.socket());
    let listener = UnixListener::bind(&at).unwrap();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.unwrap();
            let server = UnixStream::connect(&real).unwrap();
            let is_silent = Arc::new(AtomicBool::new(false));
            let (mut from, mut to) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            let silences = Arc::clone(&is_silent);
            std::thread::spawn(move || {
                let (mut said, mut part) = (Vec::new(), [0; 4096]);
                while let Ok(read @ 1..) = from.read(&mut part) {
                    said.extend_from_slice(&part[..read]);
                    if said.windows(last.len()).any(|some| some == last.as_bytes()) {
                        silences.store(true, Ordering::SeqCst);
                    }
                    to.write_all(&part[..read]).unwrap();
                }
                let _ = to.shutdown(std::net::Shutdown::Both);
            });
            std::thread::spawn(move || {
                let (mut server, mut client, mut part) = (server, client, [0; 4096]);
                while let Ok(read @ 1..) = server.read(&mut part) {
                    if !is_silent.load(Ordering::SeqCst) && client.write_all(&part[..read]).is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    at
}

/// It was asked, and the answer with its number has not come. The server hears
/// that it is taken back all the same.
#[test]
fn a_question_is_taken_back_while_it_is_being_asked() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let quiet = silent_after(&server, "Are you there?");
    let mut command = phux_command(server.home.path(), &quiet);
    command
        .args(["ask", "--wait", "--id", "go", &at, "Are you there?"])
        .env("PHUX_TIMEOUT", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    until("the question", || {
        (open_in(&server, &at)["id"] == "go").then_some(())
    });
    send(&child, Signal::SIGINT);
    until("it ends", || child.try_wait().unwrap());
    let said = ended(child);
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("has not said that it took"), "{said:?}");
    assert_eq!(open_in(&server, &at), Value::Null);
}

/// The new program knows nothing of what was asked before it, and a used name is
/// as good as any there.
#[test]
fn a_question_ends_with_the_program_it_was_asked_in() {
    let server = Server::new();
    let kept = ["spawn", "--retain", "--session", "work", "--", "sh"];
    let _work = with(&server, "work", &["cat"]);
    let made = phux(&server, &kept);
    let at = made.out.trim().to_owned();
    let child = waits(&server, &[&at, "Go?"]);
    asks_in(&server, &at);
    answer(&server, &at, "go", "yes").ok();
    assert_eq!(ended(child).out, "yes\n");

    let child = waits(&server, &[&at, "Go?"]);
    asks_in(&server, &at);
    phux(&server, &["send-keys", &at, "exit", "Enter"]).ok();
    let gone = ended(child);
    assert_eq!(gone.code, Some(1), "{gone:?}");
    until("it runs again", || {
        (phux(&server, &["relaunch", &at]).code == Some(0)).then_some(())
    });

    let child = waits(&server, &[&at, "Go?"]);
    asks_in(&server, &at);
    answer(&server, &at, "go", "again").ok();
    assert_eq!(ended(child).out, "again\n");
}

/// Enter in a menu takes what is marked there, also after "no" was pasted.
#[test]
fn a_dialog_of_an_agent_is_answered_in_its_pane_alone() {
    let server = Server::new();
    let ask = ["ask", "--for-program", "--id", "go"];
    let shell = with(&server, "shell", &["cat"]);
    let refused = phux(&server, &[&ask[..], &[&shell, "Go?"]].concat());
    assert_eq!(refused.code, Some(1), "{refused:?}");
    assert!(refused.err.contains("no agent"), "{refused:?}");

    let script = "stty -icanon; echo rea''dy; cat; :";
    let at = with(&server, "agent", &[&claude(&server), "-c", script]);
    shows(&server, &at, "ready");
    until("the agent in front", || {
        let asked = phux(&server, &[&ask[..], &[&at, "Go?"]].concat());
        (asked.code == Some(0)).then_some(())
    });
    let no = answer(&server, &at, "go", "no");
    assert_ne!(no.code, Some(0), "{no:?}");
    // The agent itself waits for an answer when its hook tells of a dialog.
    let child = waits(&server, &[&at, "Really?"]);
    until("the question", || {
        (open_in(&server, &at)["question"] == "Really?").then_some(())
    });
    let hook = phux(&server, &[&ask[..], &[&at, "Claude needs you"]].concat());
    assert_eq!(hook.code, Some(1), "{hook:?}");
    answer(&server, &at, "go", "certainly").ok();
    assert_eq!(ended(child).out, "certainly\n");
    phux(&server, &["send-keys", &at, "last words", "Enter"]).ok();
    shows(&server, &at, "last words");
    let screen = phux(&server, &["snapshot", &at]).out;
    assert!(!screen.contains("no\n"), "{screen}");
}

/// A cold start ends whoever would read the answer, so no question outlives it.
/// The person finds that in the pane, and whoever comes for the answer hears it.
/// Nothing that was asked or answered is in the store.
#[test]
fn a_question_that_a_restart_ended_is_not_gone_without_a_word() {
    let mut server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let quiet = with(&server, "quiet", &["sh"]);
    phux(&server, &["ask", "--id", "said", &at, "Which?"]).ok();
    answer(&server, &at, "said", "certainly").ok();
    phux(&server, &["ask", "--id", "cold", &at, "Drop them?"]).ok();
    phux(&server, &["ask", "--id", "over", &quiet, "Which?"]).ok();
    answer(&server, &quiet, "over", "certainly").ok();
    let waited = with(&server, "waited", &["sh"]);
    let child = waits(&server, &[&waited, "Go?"]);
    asks_in(&server, &waited);

    server.restart();
    let said = ended(child);
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("answered it"), "{said:?}");

    shows(&server, &at, "\"cold\"");
    let host = Client::new(&server.socket()).host_view();
    let rang = |name: &str| {
        host.sessions
            .iter()
            .find(|one| one.session.name == name)
            .unwrap()
            .unseen
    };
    assert_eq!((rang("work"), rang("waited"), rang("quiet")), (1, 1, 0));
    assert_eq!(open_in(&server, &at), Value::Null);
    let screen = phux(&server, &["snapshot", &at]).out;
    assert!(!screen.contains("said"), "that one was answered: {screen}");
    let screen = phux(&server, &["snapshot", &quiet]).out;
    assert!(!screen.contains("phux ask"), "nothing was open: {screen}");
    for file in std::fs::read_dir(server.dir()).unwrap().flatten() {
        let bytes = std::fs::read(file.path()).unwrap_or_default();
        let has = |words: &[u8]| bytes.windows(words.len()).any(|part| part == words);
        assert!(!has(b"Drop them?") && !has(b"certainly"), "{file:?}");
    }
    let result = |server: &Server, id: &str| phux(server, &["ask", "--result", id, &at]);
    for id in ["cold", "said"] {
        let said = result(&server, id);
        assert_ne!(said.code, Some(0), "{said:?}");
        assert!(said.err.contains("ended since"), "{said:?}");
    }
    assert!(result(&server, "other").err.contains("no such question"));

    // It is told once, and whoever comes late still hears it.
    server.restart();
    until("the shell", || {
        result(&server, "cold")
            .err
            .contains("ended since")
            .then_some(())
    });
    let screen = phux(&server, &["snapshot", &at]).out;
    assert!(!screen.contains("cold"), "{screen}");
}
