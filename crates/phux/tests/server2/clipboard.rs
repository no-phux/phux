//! `phux clipboard`: a program in a block reaches the clipboard of the person
//! who has that block in front, and of nobody else.

use std::path::Path;

use phux_core::OperationId;
use phux_protocol::v2::client::{BlockRead, Hello, Showing};
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::host::clipboard::{NEXT, REPLY, Refused, Reply, Wanted};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::{self as wire};

use crate::box_there::Any;
use crate::cli::phux;
use crate::client::{Client, rand_bytes, same};
use crate::life::with_sh;
use crate::server::{Server, built, until};

/// The number of the read that waits for a request, which no other has.
const WAITS: u32 = 900;

fn offers(client: &mut Client) {
    client.send(BlockRead {
        request_id: WAITS,
        caller: None,
        to: Box::new(wire::Target::Host),
        method: NEXT.to_owned(),
        args: wire::Opaque::new(JSON, "{}"),
        asked_by: None,
    });
}

fn shows(client: &mut Client, block: Option<wire::BlockKey>) {
    client.send(Showing {
        // As a client does for a tile of a linked computer.
        session: None,
        tab: None,
        block,
        zoomed: None,
        visible: None,
    });
}

fn wanted(client: &mut Client) -> Wanted {
    loop {
        if let ToClient::BlockResult(answer) = client.hear()
            && answer.request_id == WAITS
        {
            return serde_json::from_slice(&answer.result.bytes).unwrap();
        }
    }
}

fn replies(client: &mut Client, reply: &Reply) -> Result<ToClient, Failed> {
    let args = wire::Opaque::new(JSON, serde_json::to_vec(reply).unwrap());
    let operation = OperationId::from_bytes(rand_bytes());
    client.call(wire::Target::Host, REPLY, args, operation, false)
}

/// Runs a line in the pane, beside those that still run, and gives what it said on stderr and its exit code.
fn runs(
    home: &Path,
    line: &str,
    types: &dyn Fn(&str),
) -> impl FnOnce() -> (String, String) + use<> {
    let place = tempfile::tempdir_in(home).unwrap();
    let [said, code] = ["said", "code"].map(|name| place.path().join(name));
    types(&format!(
        "( ( {line} ) 2>{}; echo $? >{} ) &",
        said.display(),
        code.display()
    ));
    move || {
        let _until_it_is_read = place;
        let code = until("its end", || {
            let code = std::fs::read_to_string(&code).ok()?;
            code.ends_with('\n').then(|| code.trim().to_owned())
        });
        (std::fs::read_to_string(&said).unwrap(), code)
    }
}

/// A shell in a pane, where programs reach for the clipboard.
struct Pane {
    server: Server,
    key: wire::BlockKey,
    at: String,
}

impl Pane {
    fn new() -> Self {
        let server = Server::new();
        let block = with_sh(&server).session_view().blocks[0].block.clone();
        Self {
            server,
            key: block.key,
            at: format!("@{}", block.alias.0),
        }
    }

    /// Runs a line there, in which `CLIP` is `phux clipboard`.
    fn runs(&self, line: &str) -> impl FnOnce() -> (String, String) + use<> {
        let clip = format!("{} clipboard", built("phux").display());
        let home = self.server.home.path();
        runs(home, &line.replace("CLIP", &clip), &|line| {
            phux(&self.server, &["send-keys", &self.at, line, "Enter"]).ok();
        })
    }

    fn refuses(&self, line: &str, why: &str) {
        let (said, code) = self.runs(line)();
        assert!(said.contains(why), "{said}");
        assert_eq!(code, "1", "{said}");
    }

    /// Someone comes, and has this or nothing in front.
    fn comes(&self, front: Option<wire::BlockKey>, only_looks: bool) -> Client {
        let mut hello = Hello::new("a person");
        hello.only_looks = Some(only_looks);
        let mut client = Client::greets(&self.server.socket(), hello);
        shows(&mut client, front);
        client.host_view();
        client
    }
}

fn worked() -> (String, String) {
    (String::new(), "0".to_owned())
}

#[test]
fn a_program_reaches_the_clipboard_of_who_has_its_pane_in_front() {
    let pane = Pane::new();
    // Who only looks is not asked, nor who looks elsewhere.
    let mut looker = pane.comes(Some(pane.key), true);
    let mut other = pane.comes(None, false);
    for client in [&mut looker, &mut other] {
        offers(client);
        client.host_view();
    }
    pane.refuses("CLIP paste", "in front");
    let mut person = pane.comes(Some(pane.key), false);
    pane.refuses("echo hidden | CLIP copy", "update it there");

    offers(&mut person);
    person.host_view();
    let copied = pane.runs("printf 'hidden\\nword' | CLIP copy");
    let one = wanted(&mut person);
    assert_eq!(one.block, pane.key);
    assert_eq!(one.copy.as_deref(), Some("hidden\nword"));
    pane.refuses("CLIP paste", "waits for the clipboard already");
    let done = Reply {
        id: one.id,
        ..Reply::default()
    };
    replies(&mut other, &done).unwrap_err();
    replies(&mut person, &done).unwrap();
    assert_eq!(copied(), worked());
    replies(&mut person, &done).unwrap_err();

    // It is asked again only for the next one, which waits meanwhile.
    let pasted = pane.runs("[ \"$(CLIP paste)\" = 'hidden there' ]");
    offers(&mut person);
    let two = wanted(&mut person);
    assert_ne!(two.id, one.id);
    assert_eq!(two.copy, None);
    let text = Reply {
        id: two.id,
        text: Some("hidden there".to_owned()),
        refused: None,
    };
    replies(&mut person, &text).unwrap();
    assert_eq!(pasted(), worked());

    // The others were given nothing, and the log says who read it but not what.
    for client in [&mut looker, &mut other] {
        client.send(phux_protocol::v2::client::Ping { nonce: 1 });
        loop {
            match client.hear() {
                ToClient::Pong(_) => break,
                ToClient::BlockResult(answer) => assert_ne!(answer.request_id, WAITS),
                _ => {}
            }
        }
    }
    let audit = phux(&pane.server, &["audit", "tail", "--json"]).out;
    assert!(audit.contains("clipboard.read"), "{audit}");
    assert!(audit.contains("asked_by"), "{audit}");
    assert!(!audit.contains("hidden"), "{audit}");
}

#[test]
fn a_program_hears_why_it_reached_no_clipboard() {
    let pane = Pane::new();
    let mut person = pane.comes(Some(pane.key), false);
    offers(&mut person);
    person.host_view();
    let mut answers = |line: &str, text: Option<String>, no: Option<Refused>, why: &str| {
        let ends = pane.runs(line);
        let id = wanted(&mut person).id;
        // As a client does, before it answers.
        offers(&mut person);
        let reply = Reply {
            id,
            text,
            refused: no,
        };
        replies(&mut person, &reply).unwrap();
        let (said, code) = ends();
        assert!(said.contains(why), "{said}");
        assert_eq!(code, "1");
    };
    answers("CLIP paste", None, Some(Refused::Declined), "said no");
    let config = "clipboard-read is deny";
    answers("CLIP paste", None, Some(Refused::Disabled), config);
    let config = "clipboard-write is deny";
    answers("echo a | CLIP copy", None, Some(Refused::Disabled), config);
    let long = "a".repeat(1024 * 1024 + 1);
    answers("CLIP paste", Some(long), None, "more than 1 MiB");
    pane.refuses("CLIP copy </dev/null", "nothing to copy");
    let long = "head -c 1048577 /dev/zero | tr '\\0' a | CLIP copy";
    pane.refuses(long, "over 1 MiB");
}

/// Nobody waits for whoever goes to something else meanwhile, or leaves.
#[test]
fn a_program_hears_at_once_that_the_person_went() {
    let pane = Pane::new();
    let mut person = pane.comes(Some(pane.key), false);
    offers(&mut person);
    person.host_view();
    let ends = pane.runs("CLIP paste");
    let id = wanted(&mut person).id;
    shows(&mut person, None);
    let (said, code) = ends();
    assert!(said.contains("went to something else"), "{said}");
    assert_eq!(code, "1");
    let late = Reply {
        id,
        text: Some("hidden".to_owned()),
        refused: None,
    };
    replies(&mut person, &late).unwrap_err();
    shows(&mut person, Some(pane.key));
    offers(&mut person);
    person.host_view();
    let ends = pane.runs("CLIP paste");
    wanted(&mut person);
    drop(person);
    assert_eq!(ends().1, "1");
}

/// Its tile is shown over a connection to that computer, which offers the
/// clipboard there too.
#[test]
fn a_program_on_a_linked_computer_reaches_it_as_well() {
    let near = Any::start(2);
    let far = Any::start(2);
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    let mut there = Client::new(&far.socket());
    let sessions = there.host_view().sessions;
    let work = sessions.iter().find(|one| one.session.name == "work");
    let session = work.unwrap().session.key;
    there.watch(same(&session));
    let view = there.session_view();
    let pane = &view.blocks[0];

    let before = near.does(&["ls", "box"]);
    let mut person = Client::through(&near.socket(), "box", Hello::new("a person"));
    shows(&mut person, Some(pane.block.key));
    offers(&mut person);
    person.host_view();
    assert_eq!(near.does(&["ls", "box"]), before);
    let home = tempfile::tempdir().unwrap();
    let line = format!("echo hidden | {} clipboard copy", built("phux").display());
    let ends = runs(home.path(), &line, &|line| {
        near.does(&["send-keys", "box/@1", line, "Enter"]);
    });
    let one = wanted(&mut person);
    assert_eq!(one.copy.as_deref(), Some("hidden\n"));
    let done = Reply {
        id: one.id,
        ..Reply::default()
    };
    replies(&mut person, &done).unwrap();
    assert_eq!(ends(), (String::new(), "0".to_owned()));
}

#[test]
fn outside_a_pane_it_is_nobodys_clipboard() {
    let server = Server::new();
    let said = phux(&server, &["clipboard", "paste"]);
    assert_eq!(said.code, Some(2), "{said:?}");
}
