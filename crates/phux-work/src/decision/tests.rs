use serde_json::{Value, json};

use crate::{Error, ReadMail, Store};

#[test]
fn disabling_cartridge_leaves_mail_native_and_history_intact() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("store");
    let native = rusqlite::Connection::open(&path)?;
    native.execute_batch(crate::coord::SCHEMA)?;
    assert!(!native.table_exists(None, "decision_event")?);
    drop(native);
    let mut enabled = Store::open(&path)?;
    let original = enabled.decision("producer", "decision.put", proposal("suspended"))?;
    enabled.decision("producer", "decision.put", proposal("second"))?;
    let page = enabled.decision("producer", "decision.list", json!({"limit":1}))?;
    assert!(page["next_cursor"].is_string());
    assert_eq!(page["items"][0]["actions"][0]["action"], "deny");
    drop(enabled);
    let native = rusqlite::Connection::open(&path)?;
    native.execute_batch("INSERT INTO mail VALUES(zeroblob(16),'ask-thread','from','from','native','2026-12-21T00:00:00Z');
        INSERT INTO mail_delivery(mail_id,recipient,recipient_key) VALUES(zeroblob(16),'human','human');")?;
    let count: i64 = native.query_row("SELECT count(*) FROM decision_event", [], |r| r.get(0))?;
    assert_eq!(count, 2);
    drop(native);
    let mut enabled = Store::open(&path)?;
    assert!(
        enabled
            .decision(
                "producer",
                "decision.list",
                json!({"cursor":page["next_cursor"]})
            )
            .is_err()
    );
    assert_eq!(
        enabled.decision(
            "producer",
            "decision.get",
            json!({"id":original["item"]["id"]})
        )?,
        original
    );
    let page = enabled.decision("human", "decision.list", json!({}))?;
    assert_eq!(page["items"][2]["source"], "mail");
    Ok(())
}

fn proposal(source: &str) -> Value {
    json!({"source":source,"source_revision":1,"title":"Review","urgency":5,
        "payload":{"kind":"diff","artifact":"patch"},"provenance":{"host":"local","pane":"@666"}})
}

fn command(item: &Value, action: &str, key: &str) -> Value {
    json!({"id":item["id"],"expected_revision":item["revision"],"action":action,"request_id":key})
}

#[test]
fn ask_mail_is_private_and_independent_of_read_state() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(&root.path().join("store"))?;
    for thread in ["status", "ask-review"] {
        store.send_mail(&crate::SendMail {
            thread: thread.into(),
            from: "author".into(),
            to: vec!["recipient".into()],
            body: "review please".into(),
            operation_id: crate::OperationId::generate()?,
        })?;
    }
    let list = store.decision("recipient", "decision.list", json!({}))?;
    let item = &list["items"][0];
    assert_eq!(list["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(item["actions"], json!([]));
    let get = json!({"id":item["id"]});
    assert!(
        store
            .decision("author", "decision.get", get.clone())
            .is_err()
    );
    let private = store.decision("author", "decision.events", json!({}))?;
    assert_eq!(private["events"], json!([]));
    assert_eq!(
        store
            .read_mail(&ReadMail {
                reader: "recipient".into(),
                thread: None,
                all: false,
                mark_read: true,
                limit: 0
            })?
            .len(),
        2
    );
    assert_eq!(
        store.decision("recipient", "decision.get", get)?["item"],
        *item
    );
    assert_eq!(
        store.decision("recipient", "decision.events", json!({}))?["events"][0]["action"],
        "mail_arrived"
    );
    Ok(())
}

#[test]
fn failed_append_rolls_back_delivery_and_native_sources_are_reserved() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(&root.path().join("store"))?;
    for source in ["live:approval", "mail:abc", "mail"] {
        assert!(
            store
                .decision("producer", "decision.put", proposal(source))
                .is_err()
        );
    }
    let first = store.decision("producer", "decision.put", proposal("proposal"))?;
    let mut steer = command(&first["item"], "steer", "fail");
    steer["value"] = json!("rework");
    store.conn.execute_batch(
        "CREATE TEMP TRIGGER fail_append BEFORE INSERT ON decision_event
        BEGIN SELECT raise(ABORT,'test rollback'); END;",
    )?;
    assert!(store.decision("human", "decision.act", steer).is_err());
    let count: i64 = store
        .conn
        .query_row("SELECT count(*) FROM mail", [], |row| row.get(0))?;
    assert_eq!(count, 0);
    assert_eq!(
        store.decision("producer", "decision.list", json!({}))?["items"][0],
        first["item"]
    );
    Ok(())
}

#[test]
fn restart_steer_rework_approve_and_replay() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("store");
    let mut store = Store::open(&path)?;
    let mut input = proposal("review");
    let original = store.decision("agent@7", "decision.put", input.clone())?;
    drop(store);
    let mut store = Store::open(&path)?;
    let first = &original["item"];
    let mut steer = command(first, "steer", "rework");
    steer["value"] = json!("more tests");
    let progress = store.decision("human", "decision.act", steer.clone())?;
    assert_eq!(progress["item"]["state"], "in_progress");
    drop(store);
    let mut store = Store::open(&path)?;
    assert_eq!(
        store.decision("human", "decision.act", steer.clone())?,
        progress
    );
    steer["value"] = json!("different");
    assert!(store.decision("human", "decision.act", steer).is_err());
    assert_eq!(
        store.decision("@7", "decision.put", input.clone())?,
        progress
    );
    let mail = store.decision("@7", "decision.list", json!({"source":"mail"}))?;
    assert_eq!(mail["items"], json!([]));
    let delivered = store.read_mail(&ReadMail {
        reader: "@7".into(),
        thread: None,
        all: false,
        mark_read: true,
        limit: 0,
    })?;
    assert_eq!(delivered.len(), 1);
    let receipt: Value = serde_json::from_str(&delivered[0].body)?;
    assert_eq!(receipt["value"], "more tests");
    assert_eq!(receipt["action"], "steer");
    input["source_revision"] = json!(2);
    input["expected_revision"] = json!(2);
    let revised = store.decision("@7", "decision.put", input.clone())?;
    assert_eq!(revised["item"]["state"], "needs_you");
    assert_eq!(revised["item"]["id"], first["id"]);
    let approve = command(&revised["item"], "approve", "ok");
    assert!(
        store
            .decision("alias@7", "decision.act", approve.clone())
            .is_err()
    );
    let closed = store.decision("human", "decision.act", approve)?;
    assert_eq!(closed["item"]["revision"], 4);
    assert_eq!(closed["item"]["state"], "resolved");
    assert_eq!(store.decision("@7", "decision.put", input)?, closed);
    assert_eq!(
        store.decision("@7", "decision.put", proposal("review"))?,
        closed
    );
    assert!(
        store
            .decision(
                "human",
                "decision.act",
                command(&closed["item"], "undo", "undo")
            )
            .is_err()
    );
    let log = store.decision("human", "decision.events", json!({}))?;
    assert_eq!(log["events"].as_array().map(Vec::len), Some(4));
    assert_eq!(log["events"][1]["item"]["value"], "more tests");
    Ok(())
}

#[test]
fn rank_page_fence_undo_and_choice() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(&root.path().join("store"))?;
    for source in ["one", "two", "three"] {
        let mut put = proposal(source);
        put["payload"] = json!({"kind":"choice","choices":["a","b"]});
        if source == "three" {
            put["urgency"] = json!(7);
        }
        store.decision("agent", "decision.put", put)?;
    }
    let page = store.decision("user", "decision.list", json!({"limit":1}))?;
    let first = &page["items"][0];
    assert_eq!(first["source"], "three");
    let cursor = json!({"cursor":page["next_cursor"]});
    assert!(
        store
            .decision("other", "decision.list", cursor.clone())
            .is_err()
    );
    let rest = store.decision("user", "decision.list", cursor.clone())?;
    assert_eq!(rest["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        rest,
        store.decision("user", "decision.list", cursor.clone())?
    );
    let deferred = store.decision("user", "decision.act", command(first, "defer", "park"))?;
    assert!(store.decision("user", "decision.list", cursor).is_err());
    let undone = store.decision(
        "user",
        "decision.act",
        command(&deferred["item"], "undo", "undo"),
    )?;
    assert_eq!(undone["item"]["revision"], 3);
    assert_eq!(undone["item"]["state"], "needs_you");
    let mut choose = command(&undone["item"], "choose", "pick");
    choose["value"] = json!("z");
    assert!(
        store
            .decision("user", "decision.act", choose.clone())
            .is_err()
    );
    choose["value"] = json!("a");
    assert_eq!(
        store.decision("user", "decision.act", choose)?["item"]["value"],
        "a"
    );
    let page = store.decision("user", "decision.events", json!({"limit":2}))?;
    assert_eq!(page["next_after"], 2);
    let tail = store.decision(
        "user",
        "decision.events",
        json!({"after":page["next_after"]}),
    )?;
    assert_eq!(tail["events"][0]["seq"], 3);
    assert_eq!(tail["next_after"], page["cursor"]);
    Ok(())
}

#[test]
fn racing_harnesses_have_one_winner() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("store");
    let initial = Store::open(&path)?.decision("producer", "decision.put", proposal("ask"))?;
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let race = |actor| {
            barrier.wait();
            Store::open(&path)?.decision(
                actor,
                "decision.act",
                command(&initial["item"], "resolve", "same"),
            )
        };
        let left = scope.spawn(move || race("one"));
        let right = race("two");
        let Ok(left) = left.join() else {
            return Err(Error::Corrupt("writer panicked".into()));
        };
        assert_ne!(left.is_ok(), right.is_ok());
        Ok(())
    })?;
    let events = Store::open(&path)?.decision("user", "decision.events", json!({}))?;
    assert_eq!(events["cursor"], 2);
    Ok(())
}
