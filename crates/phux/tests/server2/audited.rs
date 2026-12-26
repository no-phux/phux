//! What a 2.0 server keeps in its audit log of what clients ask.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_protocol::v2::client::Target;
use phux_protocol::v2::terminal::{CLIPBOARD, CLIPBOARD_ARGS, ClipboardArgs, SIGNAL, Signal};
use phux_protocol::v2::{self as wire};
use serde_json::{Value, json};

use crate::cli::phux;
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
    let reads = "stty raw -echo; echo ready; head -c 11 | cat -v; exec cat";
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
    owner.type_in(view, "end");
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
