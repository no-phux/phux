//! What the server keeps in its audit log of what clients ask.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::BlockKey;
use phux_core::{OperationId, SessionKey};
use phux_protocol::v2::client::Target;
use phux_protocol::v2::terminal::{CLIPBOARD, CLIPBOARD_ARGS, ClipboardArgs, SIGNAL, Signal};
use phux_protocol::v2::{self as wire};
use serde_json::{Value, json};

use crate::cli::{phux, phux_at};
use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session};
use crate::server::Server;

/// Who gave the clipboard to which program is known afterwards, and who tried
/// what they may not. What was in it is not.
#[test]
fn the_audit_log_says_who_gave_the_clipboard_and_who_may_not() {
    let server = Server::new();
    let mut owner = Client::new(&server.socket());
    let work = session(&mut owner, "work");
    // One program reads all of it: `head` also takes what comes after its bytes, if that is there.
    let reads = "stty raw -echo; echo ready; exec cat -v";
    let program = command(&["/bin/sh", "-c", reads]);
    let block = made(&owner.done(&Request::open_tab(work, None, &OpenTab::of(program))));
    let view = owner.open_view(block, Some((80, 24)));
    owner.shows(view, "ready");

    let text = "hi".to_owned();
    let args = serde_json::to_vec(&ClipboardArgs { text }).unwrap();
    let args = wire::Opaque::new(CLIPBOARD_ARGS, args);
    let at = wire::BlockRef {
        host: same(&owner.host),
        block: same(&block),
    };
    let once = OperationId::from_bytes(rand_bytes());
    // Asked twice, it is given once: the program would show the second.
    for _ in 0..2 {
        let given = owner.call(Target::Block(at), CLIPBOARD, args.clone(), once, false);
        given.unwrap();
    }
    // It writes at the end of a line.
    owner.type_in(view, "end\n");
    owner.shows(view, "^[]52;c;aGk=");
    owner.shows(view, "end");
    assert_eq!(owner.views[&view].text().matches("aGk=").count(), 1);

    let mut looker = Client::that_looks(&server.socket());
    let once = OperationId::from_bytes(rand_bytes());
    let no = looker.call(Target::Block(at), CLIPBOARD, args.clone(), once, false);
    no.unwrap_err();
    let no = looker.signal(block, SIGNAL, Signal::Interrupt, once, false);
    no.unwrap_err();

    let said = phux(&server, &["audit", "tail", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    assert!(!said.out.contains("aGk="), "{}", said.out);
    let on = json!(format!("resource:{block}"));
    let told: Vec<_> = (said.out.lines())
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|it| [CLIPBOARD, SIGNAL].iter().any(|of| it["action"] == *of))
        .map(|it| {
            assert!(it["detail"]["name"].is_string(), "{it}");
            let what = ["kind", "outcome", "action", "target"].map(|of| it[of].clone());
            (what, it["detail"]["bytes"].clone())
        })
        .collect();
    let gave = [json!("command"), json!("allowed"), json!(CLIPBOARD), on];
    let refused = |action| {
        let what = [json!("command.refused"), json!("denied"), json!(action)];
        let [kind, outcome, action] = what;
        ([kind, outcome, action, Value::Null], Value::Null)
    };
    let bytes = json!(args.bytes.len());
    let all = [
        (gave.clone(), bytes.clone()),
        (gave, bytes),
        refused(CLIPBOARD),
        refused(SIGNAL),
    ];
    assert_eq!(told, all);
}

/// Kind, action, target and the count of what is only counted.
type Kept = (String, String, String, Option<u64>);

/// What the log holds of a client that looks at a block, renames its session,
/// types and goes, on a server whose config says `config`.
fn kept(config: &str) -> (Vec<Kept>, SessionKey, BlockKey) {
    let home = tempfile::tempdir().unwrap();
    let place = home.path().join(".config/phux");
    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(place.join("config.toml"), config).unwrap();
    let mut server = Server::at(home);
    let mut owner = Client::new(&server.socket());
    let work = session(&mut owner, "work");
    let program = command(&["/bin/cat"]);
    let block = made(&owner.done(&Request::open_tab(work, None, &OpenTab::of(program))));
    let view = owner.open_view(block, Some((80, 24)));
    owner.type_in(view, "a secret");
    owner.shows(view, "a secret");
    for _ in 0..3 {
        owner.host_view();
    }
    owner.done(&Request::rename_session(work, "play".to_owned()));
    drop(owner);
    // What is only counted is written at the latest then.
    assert!(server.end().success());
    let said = phux_at(
        server.home.path(),
        &server.socket(),
        &["audit", "tail", "--json"],
    );
    assert!(!said.out.contains("a secret"), "{}", said.out);
    let lines = said.out.lines();
    let all = lines.map(|line| serde_json::from_str::<Value>(line).unwrap());
    let text_of = |of: &Value| of.as_str().unwrap_or_default().to_owned();
    let all = all.map(|it| {
        let count = it["detail"]["count"].as_u64();
        (
            text_of(&it["kind"]),
            text_of(&it["action"]),
            text_of(&it["target"]),
            count,
        )
    });
    (all.collect(), work, block)
}

#[test]
fn the_audit_log_keeps_each_read_when_the_config_wants_it() {
    let (full, work, block) = kept("[audit]\nreads = \"full\"\n");
    let (sums, also, it) = kept("");
    let times = |log: &[Kept], kind: &str, action: &str, target: &str| {
        let same = |one: &&Kept| (&*one.0, &*one.1, &*one.2) == (kind, action, target);
        log.iter().filter(same).count()
    };
    let is_shown = format!("resource:{block}");
    assert!(times(&full, "command", "HOST_READ", "") >= 3, "{full:?}");
    assert_eq!(
        times(&full, "command", "VIEW_OPEN", &is_shown),
        1,
        "{full:?}"
    );
    assert_eq!(times(&full, "connection.open", "open", ""), 1, "{full:?}");
    assert_eq!(times(&full, "connection.close", "close", ""), 1, "{full:?}");
    assert!(full.iter().all(|one| one.3.is_none()), "{full:?}");

    let reads =
        |one: &&Kept| ["HOST_READ", "VIEW_OPEN", "open", "connection.open"].contains(&&*one.1);
    let counted = |one: Kept| one.0 == "command.summary" && one.3.is_some();
    assert!(sums.iter().filter(reads).cloned().all(counted), "{sums:?}");
    let looks = (sums.iter()).filter(|one| one.1 == "HOST_READ");
    assert!(looks.filter_map(|one| one.3).sum::<u64>() >= 3, "{sums:?}");

    // A change is there each time, and says what it was about.
    for (log, session, block) in [(&full, work, block), (&sums, also, it)] {
        let session = format!("session:{session}");
        let block = format!("resource:{block}");
        assert_eq!(
            times(log, "command", "APPLY session_rename", &session),
            1,
            "{log:?}"
        );
        assert_eq!(
            times(log, "command", "APPLY tab_open", &block),
            1,
            "{log:?}"
        );
    }
}
