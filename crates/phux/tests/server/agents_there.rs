//! Agents on a linked computer, over the edge that people have: which ones
//! there are, what they ask, and who may answer.

use std::error::Error;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use phux_protocol::v2::client::Hello;
use phux_protocol::v2::host::AGENTS;
use phux_protocol::v2::server::Failed;
use serde_json::Value;

use crate::cli::Said;
use crate::client::Client;
use crate::line::Computer;
use crate::person::configure;
use crate::phone::{Paired, between::Between};
use crate::read::read;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// It asks twice, the second time when there is the file `again`, and writes
/// down what it is told.
const ASKS: &str = r#"stty -icanon
asks() {
    printf '\033]2;phux-ask[go]:Is it %s?\007' "$1"
    read -r said
    printf '\033]2;done\007'
    echo "$1 $said" >>got
}
asks first
while [ ! -e again ]; do sleep 0.1; done
asks second
while read -r line; do echo "$line" >>got; done
"#;

/// A computer that has another one linked as `box`.
struct Both {
    near: Computer,
    far: Paired,
    line: Between,
    server: std::process::Child,
}

impl Both {
    /// `scope` is what the one may do on the other.
    fn new(scope: &str) -> Tested<Self> {
        let there = Computer::new()?;
        let home = there.home.path();
        // Only the person's own shell knows where they put their agents.
        let tools = home.join("tools");
        fs::create_dir(&tools)?;
        symlink("/bin/sh", tools.join("claude"))?;
        let shell = home.join("shell");
        let text = "#!/bin/sh\nPATH=\"$HOME/tools:$PATH\" exec /bin/sh \"$@\"\n";
        fs::write(&shell, text)?;
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755))?;
        let shell = shell.to_str().ok_or("no text")?;
        configure(home, &format!("[defaults]\nshell = {shell:?}\n"))?;
        fs::write(home.join("asks"), ASKS)?;

        let far = Paired::on(there, Computer::socket, |_| Ok(scope.to_owned()))?;
        let line = Between::udp(far.quic)?;
        let near = Computer::new()?;
        let settings = format!(
            "[defaults]\nshell = \"/bin/sh\"\n\n[[satellites]]\nname = \"box\"\n\
             endpoint = \"quic://{}\"\n{}",
            line.at, far.trust
        );
        configure(near.home.path(), &settings)?;
        let server = near.starts(&["--session", "ours"])?;
        Ok(Self {
            near,
            far,
            line,
            server,
        })
    }

    /// What waits for an answer in its first block: the question and its name.
    fn question(&self) -> Option<(String, String)> {
        let said = self.near.phux(&["agent", "questions", "box/@1"]).ok()?;
        question_in(&said)
    }

    /// Wait until it asks that, and say how the question is named.
    fn asks(&self, what: &str) -> String {
        until(what, || {
            let (asked, id) = self.question()?;
            asked.contains(what).then_some(id)
        })
    }

    fn answers(&self, id: &str, text: &str) -> Tested<Said> {
        answers(&self.near, "box/@1", id, text)
    }

    /// Wait until the agent was told that, and nothing else.
    fn got(&self, all: &str) {
        until(all, || {
            let read = fs::read_to_string(self.far.here.home.path().join("got")).ok()?;
            assert!(all.starts_with(&read), "{read:?} is not of {all:?}");
            (read == all).then_some(())
        });
    }

    fn end(mut self) -> Tested {
        self.near.stops()?;
        self.server.wait()?;
        self.far.here.stops()?;
        self.far.server.wait()?;
        Ok(())
    }
}

fn question_in(said: &Said) -> Option<(String, String)> {
    let listed: Value = serde_json::from_str(&said.out).ok()?;
    let one = listed["questions"].get(0)?;
    Some((one["question"].as_str()?.into(), one["id"].as_str()?.into()))
}

fn answers(from: &Computer, at: &str, id: &str, text: &str) -> Tested<Said> {
    let args = ["agent", "answer", "--allow-unlisted", "--id", id];
    from.phux(&[&args[..], &["--text", text, at]].concat())
}

/// Which agents there are, or why that is not said.
fn agents(client: &mut Client) -> Result<Vec<String>, Failed> {
    let said = read(client, AGENTS, &serde_json::json!({}))?;
    Ok(serde_json::from_slice(&said.bytes).unwrap())
}

#[test]
fn an_agent_on_a_linked_computer_is_found_and_answered() -> Tested {
    let both = Both::new("*@global")?;
    let near = &both.near;
    until("the link", || {
        let listed = near.phux(&["ls", "box"]).ok()?;
        listed.out.contains("work").then_some(())
    });
    let mut there = Client::through(&near.socket(), "box", Hello::new("a test"));
    assert_eq!(agents(&mut there).unwrap(), ["claude"]);
    // Each computer says what it has itself.
    let mut here = Client::new(&near.socket());
    assert!(agents(&mut here).unwrap().iter().all(|one| one != "claude"));

    near.does(&["send-keys", "box/@1", "claude asks", "Enter"])?;
    let id = both.asks("first");
    let said = both.answers(&id, "yes")?;
    assert_eq!(said.code, Some(0), "{said:?}");
    both.got("first yes\n");

    // It asks again while nobody can hear it, and waits for its answer.
    both.line.loses_answers();
    both.line.loses_questions();
    let home = both.far.here.home.path();
    fs::write(home.join("again"), "")?;
    until("it asks", || {
        let said = both.far.here.phux(&["agent", "questions", "@1"]).ok()?;
        question_in(&said)?.0.contains("second").then_some(())
    });
    both.line.changes();
    let id = both.asks("second");
    let said = both.answers(&id, "certainly")?;
    assert_eq!(said.code, Some(0), "{said:?}");
    both.got("first yes\nsecond certainly\n");
    // Once, whoever tries again.
    let again = both.answers(&id, "certainly")?;
    assert_ne!(again.code, Some(0), "{again:?}");
    near.does(&["send-keys", "box/@1", "a line", "Enter"])?;
    both.got("first yes\nsecond certainly\na line\n");

    let mut there = Client::through(&near.socket(), "box", Hello::new("a test"));
    assert_eq!(agents(&mut there).unwrap(), ["claude"]);
    both.end()
}

/// Who may type there and is not its owner can answer only in the block itself.
#[test]
fn who_types_on_a_linked_computer_is_not_its_person() -> Tested {
    let both = Both::new("inventory,observe,create,bind,input,signal,organize@global")?;
    let near = &both.near;
    until("the link", || {
        let listed = near.phux(&["ls", "box"]).ok()?;
        listed.out.contains("work").then_some(())
    });
    near.does(&["send-keys", "box/@1", "claude asks", "Enter"])?;
    let id = both.asks("first");
    let said = both.answers(&id, "yes")?;
    assert!(said.err.contains("only the owner"), "{said:?}");
    assert!(!both.far.here.home.path().join("got").exists());
    near.does(&["send-keys", "box/@1", "typed", "Enter"])?;
    both.got("first typed\n");
    both.end()
}

/// It hears that there is a question, and the agent goes on waiting.
#[test]
fn who_only_looks_at_a_linked_computer_answers_nobody() -> Tested {
    let both = Both::new("inventory,observe@global")?;
    let home = both.far.here.home.path();
    both.far
        .here
        .does(&["send-keys", "@1", "claude asks", "Enter"])?;
    let id = both.asks("first");
    let said = both.answers(&id, "yes")?;
    assert_ne!(said.code, Some(0), "{said:?}");
    let mut there = Client::through(&both.near.socket(), "box", Hello::new("a test"));
    assert!(agents(&mut there).is_err());
    assert_eq!(both.question().ok_or("no question")?.1, id);
    assert!(!home.join("got").exists());

    let own = answers(&both.far.here, "@1", &id, "no")?;
    assert_eq!(own.code, Some(0), "{own:?}");
    both.got("first no\n");
    both.end()
}
