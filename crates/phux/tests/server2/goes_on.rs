//! What ran when the server ended goes on where it was, if it is known how.
//! Anything else waits for the person who had it run.

use std::error::Error;
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Target;
use phux_protocol::v2::host::{JSON, REVIEW, Reviewed};
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{CONVERSATION, CONVERSATION_ARGS, Conversation};
use portable_pty::CommandBuilder;
use serde_json::json;
use tempfile::TempDir;

use crate::cli::{Said, phux_at, phux_command};
use crate::client::{Client, rand_bytes, same};
use crate::desk::cells;
use crate::life::{command, made, session, shell, state};
use crate::person::configure;
use crate::server::{built, tell, until};

type Tested = Result<(), Box<dyn Error>>;

/// An agent as its integration has it. It writes how it was started, and is
/// there until it is ended.
const AGENT: &str = r#"schema_version = 1
id = "acme"
display_name = "Acme"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_ACME_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]

[agent_identity]
name = "acme"
kind = "acme"

[launch]
command = ["/bin/sh", "${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
"#;

/// `phux server`, which starts again what ended with the one before.
struct Home {
    home: TempDir,
    child: Child,
}

impl Home {
    fn new(config: &str) -> Result<Self, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        let plugin = home.path().join("plugin");
        fs::create_dir_all(plugin.join("integrations"))?;
        fs::write(
            plugin.join("phux-plugin.toml"),
            "id = 'test.acme'\nname = 'Acme'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n",
        )?;
        fs::write(plugin.join("integrations/acme.toml"), AGENT)?;
        fs::write(
            plugin.join("agent.sh"),
            "echo \"agent $*\" >> ran\nexec sleep 600\n",
        )?;
        let manifest = plugin.join("phux-plugin.toml").display().to_string();
        let plugins = format!("[[plugins]]\nmanifest = {manifest:?}\n");
        configure(home.path(), &format!("{config}\n{plugins}"))?;
        let child = Self::start(&home)?;
        Ok(Self { home, child })
    }

    fn start(home: &TempDir) -> Result<Child, Box<dyn Error>> {
        let socket = home.path().join("two/phux2.sock");
        drop(fs::remove_file(&socket));
        fs::create_dir_all(home.path().join("two"))?;
        let mut command = phux_command(home.path(), &socket);
        let command = command.args(["server", "--no-seed"]);
        let quiet = command.stdin(Stdio::null()).stdout(Stdio::null());
        let child = quiet.stderr(Stdio::null()).spawn()?;
        until("a server", || UnixStream::connect(&socket).ok());
        Ok(child)
    }

    fn socket(&self) -> PathBuf {
        self.home.path().join("two/phux2.sock")
    }

    fn end(&mut self, signal: i32) -> Tested {
        tell(&self.child, signal);
        self.child.wait()?;
        Ok(())
    }

    /// End it like that, and start the next.
    fn again(&mut self, signal: i32) -> Tested {
        self.end(signal)?;
        self.child = Self::start(&self.home)?;
        Ok(())
    }

    fn phux(&self, args: &[&str]) -> Said {
        phux_at(self.home.path(), &self.socket(), args)
    }

    /// What was started, in this order.
    fn ran(&self, all: &[&str]) {
        let path = self.home.path().join("ran");
        until(&format!("{all:?}"), || {
            let ran = fs::read_to_string(&path).ok()?;
            let ran: Vec<_> = ran.lines().map(str::trim).collect();
            assert!(ran.len() <= all.len(), "{ran:?} and not {all:?}");
            (ran == all).then_some(())
        });
    }

    /// The agent has no conversation to go on with, and says so.
    fn waits(&self) {
        until("it says so", || {
            let shown = self.phux(&["snapshot", "--rendered", "work"]).out;
            let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
            shown
                .contains("so it would begin a new one. Press Enter")
                .then_some(())
        });
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            drop(self.end(libc::SIGTERM));
        }
    }
}

pub fn at(client: &Client, block: BlockKey) -> wire::BlockRef {
    wire::BlockRef {
        host: same(&client.host),
        block: same(&block),
    }
}

/// The agent, or its hook, says which conversation it has.
fn talks(home: &Home, block: BlockKey, id: &str, closed: bool) -> Tested {
    let mut client = Client::new(&home.socket());
    let to = Target::Block(at(&client, block));
    let said = Conversation {
        provider: "acme".to_owned(),
        native_id: id.to_owned(),
        closed,
    };
    let args = wire::Opaque::new(CONVERSATION_ARGS, serde_json::to_vec(&said)?);
    let operation = OperationId::from_bytes(rand_bytes());
    let done = client.call(to, CONVERSATION, args, operation, false);
    assert!(matches!(done, Ok(ToClient::BlockResult(_))), "{done:?}");
    Ok(())
}

#[test]
fn an_agent_goes_on_with_its_conversation() -> Tested {
    let mut home = Home::new("")?;
    let agent = home.home.path().join("plugin/agent.sh");
    let agent = agent.to_str().ok_or("no text")?;
    let block = {
        let mut client = Client::new(&home.socket());
        let work = session(&mut client, "work");
        let mut opening = command(&["/bin/sh", agent]);
        opening.block.on_end = OnEnd::Keep;
        made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))))
    };
    home.ran(&["agent"]);
    talks(&home, block, "one", false)?;
    home.again(libc::SIGKILL)?;
    home.ran(&["agent", "agent --resume one"]);

    // It began another, and one that is over is not the one it has.
    talks(&home, block, "two", false)?;
    talks(&home, block, "one", true)?;
    home.again(libc::SIGTERM)?;
    home.ran(&["agent", "agent --resume one", "agent --resume two"]);

    // The next server knows it although nobody says it again.
    let upgraded = home.phux(&["upgrade", "--json"]);
    assert_eq!(upgraded.code, Some(0), "{upgraded:?}");
    talks(&home, block, "three", false)?;
    let upgraded = home.phux(&["upgrade", "--json"]);
    assert_eq!(upgraded.code, Some(0), "{upgraded:?}");
    home.again(libc::SIGKILL)?;
    let mut all = vec!["agent", "agent --resume one", "agent --resume two"];
    all.push("agent --resume three");
    home.ran(&all);

    // It has none any more. It says so, and does not quietly begin another.
    talks(&home, block, "three", true)?;
    home.again(libc::SIGKILL)?;
    home.waits();
    home.ran(&all);
    Ok(())
}

/// The hook of an integration says it by opening a session, and knows no more
/// of the server.
#[test]
fn an_agents_session_says_which_conversation_goes_on() -> Tested {
    let mut home = Home::new("")?;
    let agent = home.home.path().join("plugin/agent.sh");
    let agent = agent.to_str().ok_or("no text")?;
    let made = home.phux(&["new", "--json", "-s", "work", "--", "/bin/sh", agent]);
    let at = format!("@{}", made.json()["terminal_id"]);
    home.ran(&["agent"]);
    let opens = |home: &Home, id: &[&str]| {
        let open = ["agent", "session", "open", "--provider", "acme"];
        let opened = home.phux(&[&open[..], id, &[&at]].concat());
        assert_eq!(opened.code, Some(0), "{opened:?}");
        assert_eq!(opened.err, "");
        opened.out.trim().to_owned()
    };
    let one = opens(&home, &["--native-id", "one"]);
    // It began another: the first one is over only after that.
    opens(&home, &["--native-id", "two"]);
    let closed = home.phux(&["agent", "session", "close", &one]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    home.again(libc::SIGKILL)?;
    let all = ["agent", "agent --resume two"];
    home.ran(&all);

    // One without a name of its own says nothing of that.
    let nameless = opens(&home, &[]);
    let two = opens(&home, &["--native-id", "two"]);
    for session in [nameless, two] {
        let closed = home.phux(&["agent", "session", "close", &session]);
        assert_eq!(closed.code, Some(0), "{closed:?}");
        assert_eq!(closed.err, "");
    }
    home.again(libc::SIGKILL)?;
    home.waits();
    home.ran(&all);
    Ok(())
}

pub fn review(client: &mut Client, block: BlockKey) -> Result<Reviewed, Box<dyn Error>> {
    let args = json!({ "block": block }).to_string();
    let answer = client.ask(|request_id| {
        let read = wire::client::BlockRead {
            request_id,
            caller: None,
            to: Box::new(Target::Host),
            method: REVIEW.to_owned(),
            args: wire::Opaque::new(JSON, args.into_bytes()),
            asked_by: None,
        };
        read.into()
    });
    match answer {
        Ok(ToClient::BlockResult(answer)) => Ok(serde_json::from_slice(&answer.result.bytes)?),
        other => Err(format!("{other:?}").into()),
    }
}

fn revision(client: &Client, block: BlockKey) -> Option<phux_core::Revision> {
    Some(client.mirror.view()?.block(block)?.revision)
}

/// `phux relaunch --approve-raw` at a terminal, where a person types this.
fn answers(home: &Home, key: &str, answer: &str) -> Result<String, Box<dyn Error>> {
    let mut command = CommandBuilder::new(built("phux"));
    command.env_clear();
    command.env("HOME", home.home.path());
    command.env("TERM", "xterm-256color");
    command.env("PHUX_SOCKET", home.socket());
    command.cwd(home.home.path());
    command.args(["relaunch", key, "--approve-raw"]);
    let pair = portable_pty::native_pty_system().openpty(cells(200, 24))?;
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let mut shown = Vec::new();
    let mut byte = [0];
    while !shown.ends_with(b"[y/N] ") && matches!(reader.read(&mut byte), Ok(1)) {
        shown.extend(byte);
    }
    writeln!(pair.master.take_writer()?, "{answer}")?;
    // On Linux the end of a terminal is an error.
    drop(reader.read_to_end(&mut shown));
    child.wait()?;
    Ok(String::from_utf8_lossy(&shown).into_owned())
}

/// Whoever is in a block has the same socket as its owner, and may be an
/// agent that would like its own yes.
#[test]
fn nobody_says_yes_from_inside_of_a_block() -> Tested {
    let home = Home::new("[defaults]\nshell = \"/bin/sh\"\n")?;
    let made = home.phux(&["new", "--json", "-s", "work"]).json();
    let shell = format!("@{}", made["terminal_id"]);
    let spawn = ["spawn", "--retain", "--session", "work", "--"];
    let made = home.phux(&[&spawn[..], &["/bin/sh", "-c", "echo ran >> ran"]].concat());
    let block = made.out.trim();
    home.ran(&["ran"]);
    let types = |text: &str| {
        let typed = home.phux(&["send-keys", &shell, text, "Enter"]);
        assert_eq!(typed.code, Some(0), "{typed:?}");
    };
    let shows = |text: &str| {
        until(text, || {
            let screen = home.phux(&["snapshot", &shell]).out;
            screen.contains(text).then_some(())
        });
    };
    types(&format!(
        "{} relaunch {block} --approve-raw",
        built("phux").display()
    ));
    shows("only a person has");
    home.ran(&["ran"]);
    Ok(())
}

#[test]
fn a_command_runs_again_only_when_a_person_says_so() -> Tested {
    let mut home = Home::new("")?;
    let script = "echo ran $0 >> ran; exec sleep 600";
    let argv = ["/bin/sh", "-c", script, "secret"];
    let (block, work) = {
        let mut client = Client::new(&home.socket());
        let work = session(&mut client, "work");
        let opening = OpenTab::of(command(&argv));
        let block = made(&client.done(&Request::open_tab(work, None, &opening)));
        client.until("it is on record", |client| {
            state(client, block) == Some(RunState::Running)
        });
        (block, work)
    };
    home.ran(&["ran secret"]);
    home.again(libc::SIGKILL)?;

    let dry = home.phux(&["restore", "--json", "--dry-run"]).json();
    let action = dry["restored"][0]["action"].as_str().ok_or("no action")?;
    assert!(
        action.starts_with("refused: ") && action.ends_with("secret"),
        "{dry}"
    );
    let refused = home.phux(&["restore", "--json"]);
    assert_eq!(refused.code, Some(2), "{refused:?}");
    let refused: serde_json::Value = serde_json::from_str(&refused.out)?;
    let refused = &refused["restored"][0];
    assert_eq!(refused["code"], "confirmation_required");
    let how = refused["review"].as_str().ok_or("no way to agree")?;
    assert!(how.ends_with(" --approve-raw"), "{how}");

    // A person who reads it at a terminal, and says no.
    let (key, _) = how
        .strip_prefix("phux relaunch ")
        .and_then(|how| how.split_once(' '))
        .ok_or("no key")?;
    let shown = answers(&home, key, "n")?;
    assert!(
        shown.contains("secret") && shown.contains("not confirmed"),
        "{shown}"
    );

    let mut client = Client::new(&home.socket());
    client.watch(work);
    let title = |client: &Client| {
        let view = client.mirror.view()?;
        view.live_of(block)?.status.as_ref()?.title.clone()
    };
    assert_eq!(title(&client).as_deref(), Some("sh"), "and no argument");
    let read = review(&mut client, block)?;
    assert!(read.needs_owner);
    assert_eq!(read.argv, argv);
    let seen = revision(&client, block).ok_or("no block")?;
    let operation = OperationId::from_bytes(rand_bytes());
    let other = Request::run_reviewed(block, seen, [7; 32]);
    let no = client.apply(operation, &other).err().ok_or("it did")?;
    assert_eq!(no.refusal.map(|no| no.reason), Some("not_reviewed".into()));

    let yes = Request::run_reviewed(block, seen, read.options_digest);
    let operation = OperationId::from_bytes(rand_bytes());
    for _ in 0..2 {
        client
            .apply(operation, &yes)
            .map_err(|no| format!("{no:?}"))?;
    }
    home.ran(&["ran secret", "ran secret"]);
    client.until("it is on record", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let running = review(&mut client, block).err().ok_or("it is over")?;
    assert!(running.to_string().contains("still running"), "{running}");

    // And says yes.
    home.again(libc::SIGKILL)?;
    let shown = answers(&home, key, "y")?;
    assert!(shown.contains("relaunched"), "{shown}");
    home.ran(&["ran secret"; 3]);

    // Enter, which reads nothing first.
    home.again(libc::SIGTERM)?;
    let mut client = Client::new(&home.socket());
    client.watch(work);
    let seen = revision(&client, block).ok_or("no block")?;
    client.done(&Request::run_again(block, seen, None));
    client.until("again", |client| {
        state(client, block) == Some(RunState::Running)
    });
    home.ran(&["ran secret"; 4]);
    Ok(())
}

/// It says how in a signed report, as `phux` tells it to in its environment.
const EDITOR: &str = r#"#!/bin/sh
echo "ed $1" >> "$HOME/ran"
[ "$1" = done ] && exit 0
b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
body=$(printf 'pid=%s:time=%s:argv=%s,%s' "$$" "$(date +%s)" "$(b64 "$0")" "$(b64 "$2")")
mac=$(printf '%s:%s' "$body" "$OSC7577_TOKEN" | { sha256sum 2>/dev/null || shasum -a 256; } | cut -c1-64)
printf '\033]7577;%s:mac=%s\033\\' "$body" "$mac"
echo "it is open"
read -r line
"#;

/// Whether the store there has a report.
fn has_said(dir: &Path) -> std::io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let has = if path.is_dir() {
            has_said(&path)?
        } else {
            let mark = b"\"program\":{";
            let bytes = fs::read(&path).unwrap_or_default();
            bytes.windows(mark.len()).any(|part| part == mark)
        };
        if has {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn a_program_that_said_how_is_tried_once_in_its_shell() -> Tested {
    if nix::unistd::geteuid().is_root() {
        return Ok(());
    }
    let trust = "[defaults]\nshell = \"/bin/sh\"\n[restore]\nprogram-resume = true\n\
                 [[restore.trust]]\ncommand = \"ed\"\n";
    let mut home = Home::new(trust)?;
    let ed = home.home.path().join("ed");
    fs::write(&ed, EDITOR)?;
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o755))?;
    let trust = trust.replace("\"ed\"", &format!("{:?}", ed.display().to_string()));
    configure(home.home.path(), &trust)?;
    home.again(libc::SIGTERM)?;

    let made = home.phux(&["new", "--json", "-s", "work"]).json();
    let pane = format!("@{}", made["terminal_id"]);
    let types = |home: &Home, line: &str| {
        let typed = home.phux(&["send-keys", &pane, line, "Enter"]);
        assert_eq!(typed.code, Some(0), "{typed:?}");
    };
    let shows = |home: &Home, text: &str| {
        until(text, || {
            let said = home.phux(&["snapshot", &pane]);
            said.out.contains(text).then_some(())
        });
    };
    types(&home, &format!("{} new done", ed.display()));
    shows(&home, "it is open");
    // The report is on record a moment after it is shown.
    until("it is kept", || {
        has_said(&home.home.path().join(".local/state"))
            .ok()?
            .then_some(())
    });
    home.again(libc::SIGKILL)?;
    home.ran(&["ed new", "ed done"]);
    // It is over, and its shell is there.
    types(&home, "echo $((40+2))");
    shows(&home, "42");
    home.again(libc::SIGKILL)?;
    types(&home, "echo $((41+2))");
    shows(&home, "43");
    home.ran(&["ed new", "ed done"]);
    Ok(())
}

/// Clients come in while the server looks at what ended. What they start then
/// may be over before its turn comes, and is not to run once more.
#[test]
fn what_a_person_starts_meanwhile_runs_once() -> Tested {
    let place = tempfile::tempdir()?;
    let program = place.path().join("one");
    fs::write(
        &program,
        "#!/bin/sh\necho ran >> ran\n[ -e over ] && exit 0\nexec sleep 600\n",
    )?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    let path = program.display().to_string();
    let mut home = Home::new(&format!("[defaults]\nshell = {path:?}\n"))?;
    let mut client = Client::new(&home.socket());
    let work = session(&mut client, "work");
    let mut keeps = |mut opening: Opening| {
        opening.block.on_end = OnEnd::Keep;
        made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))))
    };
    let others = [(); 40].map(|()| keeps(command(&["/bin/true"])));
    let block = keeps(shell());
    let is = |client: &Client, block, wanted| state(client, block) == Some(wanted);
    client.until("all of it is on record", |client| {
        let mut others = others.iter();
        is(client, block, RunState::Running) && others.all(|one| is(client, *one, RunState::Ended))
    });
    home.ran(&["ran"]);
    let run = |client: &Client| Some(client.mirror.view()?.block(block)?.run.as_ref()?.id);
    let first = run(&client);
    fs::write(home.home.path().join("over"), "")?;
    home.again(libc::SIGKILL)?;

    let mut client = Client::new(&home.socket());
    client.watch(work);
    let seen = revision(&client, block).ok_or("no block")?;
    // Unless the server was first. Only one of them starts it.
    if run(&client) == first {
        let operation = OperationId::from_bytes(rand_bytes());
        drop(client.apply(operation, &Request::run_again(block, seen, None)));
    }
    client.until("the server has looked at all of them", |client| {
        let has_title = |block: &BlockKey| {
            let live = client.mirror.view()?.live_of(*block)?;
            live.status.as_ref()?.title.as_ref().map(|_| ())
        };
        let mut others = others.iter();
        run(client) != first
            && is(client, block, RunState::Ended)
            && others.all(|one| has_title(one).is_some())
    });
    home.ran(&["ran", "ran"]);
    Ok(())
}
