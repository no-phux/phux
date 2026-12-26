//! Plugin values: they survive a restart, leave with their place, and keep
//! their bounds.

use phux_core::block::{BlockKey, CloseTarget, Outcome, TabKey};
use phux_core::{PrincipalId, SessionLifetime, Stamp};
use phux_server::org_store::v2::{DataRefuse, Place, Store};
use rusqlite::Connection;

use super::server::{Server, plain};
use crate::host::{close, new_tab};

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn place(server: &mut Server) -> (phux_core::SessionKey, BlockKey) {
    let session = server.session("work", SessionLifetime::Persistent);
    let block = server.block(plain(), new_tab(session));
    (session, block)
}

#[test]
fn a_restart_keeps_a_value() -> Tested {
    let mut server = Server::new();
    let (_, block) = place(&mut server);
    let wrote = server
        .store
        .data_put("block", block.as_bytes(), "note", Some(b"hi"), Some(0))?;
    assert_eq!(wrote, 1);
    let (dir, _, now) = server.stop();
    let again = Store::open(&dir.path().join("v2.sqlite3"), now)?;
    let kept = again.store.data_get("block", block.as_bytes(), "note")?;
    let kept = kept.map(|kept| (kept.value, kept.revision));
    assert_eq!(kept, Some((b"hi".to_vec(), 1)));
    Ok(())
}

#[test]
fn closing_the_block_removes_its_values_and_an_older_store_still_opens() -> Tested {
    let mut server = Server::new();
    let (session, block) = place(&mut server);
    let tab = server
        .host
        .model
        .tab_of(block)
        .map(|tab| tab.key)
        .ok_or("it is in no tab")?;
    server
        .store
        .data_put("block", block.as_bytes(), "note", Some(b"hi"), Some(0))?;
    server
        .store
        .data_put("tab", tab.as_bytes(), "note", Some(b"tab"), Some(0))?;
    server
        .store
        .data_put("session", session.as_bytes(), "note", Some(b"ses"), Some(0))?;
    server
        .store
        .data_put("host", &[], "note", Some(b"host"), Some(0))?;
    server.end(block, Outcome::Unobserved);
    server.ok(close(CloseTarget::Session(session), 0));
    let (dir, _, now) = server.stop();
    let path = dir.path().join("v2.sqlite3");
    let opened = Store::open(&path, now)?;
    assert!(
        opened
            .store
            .data_get("block", block.as_bytes(), "note")?
            .is_none()
    );
    assert!(
        opened
            .store
            .data_get("tab", tab.as_bytes(), "note")?
            .is_none()
    );
    assert!(
        opened
            .store
            .data_get("session", session.as_bytes(), "note")?
            .is_none()
    );
    assert_eq!(
        opened
            .store
            .data_get("host", &[], "note")?
            .map(|kept| kept.value),
        Some(b"host".to_vec())
    );
    drop(opened);
    Connection::open(&path)?.execute_batch("DROP TABLE data")?;
    let mut older = Store::open(&path, Stamp(now.0 + 1))?;
    assert!(older.store.data_get("host", &[], "note")?.is_none());
    older
        .store
        .data_put("host", &[], "again", Some(b"ok"), Some(0))?;
    Ok(())
}

/// Which session a person was shown last is known after a restart, is nobody
/// else's, and is the one before when that one is gone.
#[test]
fn a_person_comes_back_to_the_session_shown_last() -> Tested {
    let mut server = Server::new();
    let [work, side, never] =
        ["work", "side", "never"].map(|name| server.session(name, SessionLifetime::Persistent));
    let me = PrincipalId::Owner;
    let you = PrincipalId::Credential("phone".to_owned());
    // The clock stands still, and goes back.
    for (session, at) in [(work, 10), (side, 10), (work, 5), (side, 4)] {
        server.store.show(&me, session, None, Stamp(at))?;
    }
    server.store.show(&you, work, None, Stamp(3))?;
    let order = |store: &Store, who| -> Tested<Vec<_>> {
        Ok(store.shown(who)?.into_iter().map(|(key, _)| key).collect())
    };
    let before = server.store.shown(&me)?;
    server.store.show(&me, side, None, Stamp(99))?;
    assert_eq!(
        server.store.shown(&me)?,
        before,
        "it was the last one already"
    );
    // Where they were in one changes nothing of that.
    let place = |tab: u8, block: Option<u8>| Place {
        tab: TabKey::from_bytes([tab; 16]),
        block: block.map(|key| BlockKey::from_bytes([key; 16])),
    };
    server.store.put_place(&me, work, place(1, Some(1)))?;
    server.store.put_place(&me, work, place(2, None))?;
    server.store.put_place(&you, work, place(3, Some(3)))?;
    server.ok(close(CloseTarget::Session(never), 0));
    let crashed = server.after_crash().store;
    assert_eq!(order(&crashed, &me)?, [side, work]);
    assert_eq!(order(&crashed, &you)?, [work]);
    assert_eq!(crashed.place(&me, work)?, Some(place(2, None)));
    assert_eq!(crashed.place(&you, work)?, Some(place(3, Some(3))));
    assert_eq!(crashed.place(&me, side)?, None);
    drop(crashed);
    // What somebody looked at is for nobody who reads the session's values.
    let key: String = Connection::open(server.dir.path().join("crashed/v2.sqlite3"))?.query_row(
        "SELECT key FROM data WHERE key LIKE 'phux.%' LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    let at = work.as_bytes();
    server
        .store
        .data_put("session", at, "note", Some(b"hi"), None)?;
    assert_eq!(server.store.data_get("session", at, &key)?, None);
    for (prefix, rows) in [("", 1), ("phux.", 0), (key.as_str(), 0)] {
        let found = server.store.data_prefix("session", at, prefix)?;
        assert_eq!(found.len(), rows, "{prefix}: {found:?}");
    }
    server.ok(close(CloseTarget::Session(side), 0));
    assert_eq!(order(&server.store, &me)?, [work]);
    Ok(())
}

#[test]
fn an_old_revision_is_refused_with_the_one_it_has() -> Tested {
    let mut server = Server::new();
    let session = server.session("work", SessionLifetime::Persistent);
    let at = session.as_bytes();
    assert_eq!(
        server
            .store
            .data_put("session", at, "k", Some(b"v"), Some(0))?,
        1
    );
    let stale = server
        .store
        .data_put("session", at, "k", Some(b"w"), Some(0));
    assert!(matches!(stale, Err(DataRefuse::Stale { current: 1 })));
    assert_eq!(
        server
            .store
            .data_get("session", at, "k")?
            .map(|kept| kept.value),
        Some(b"v".to_vec())
    );
    let gone = server
        .store
        .data_put("session", at, "missing", None, Some(1));
    assert!(matches!(gone, Err(DataRefuse::Stale { current: 0 })));
    assert_eq!(server.store.data_put("session", at, "k", None, Some(1))?, 0);
    assert!(server.store.data_get("session", at, "k")?.is_none());
    Ok(())
}

#[test]
fn a_removed_key_never_has_an_old_revision_again() -> Tested {
    let mut server = Server::new();
    let store = &mut server.store;
    let read = store.data_put("host", &[], "k", Some(b"first"), Some(0))?;
    store.data_put("host", &[], "k", None, None)?;
    store.data_put("host", &[], "k", Some(b"another's"), Some(0))?;
    let late = store.data_put("host", &[], "k", Some(b"mine"), Some(read));
    assert!(matches!(late, Err(DataRefuse::Stale { .. })), "{late:?}");
    Ok(())
}

#[test]
fn each_bound_is_refused() {
    let mut server = Server::new();
    let session = server.session("work", SessionLifetime::Persistent);
    let at = session.as_bytes();
    let long = "k".repeat(257);
    let over = server
        .store
        .data_put("session", at, &long, Some(b"v"), Some(0));
    assert!(matches!(over, Err(DataRefuse::Bound(_))));
    let big = vec![0; 64 * 1024 + 1];
    let over = server
        .store
        .data_put("session", at, "big", Some(&big), Some(0));
    assert!(matches!(over, Err(DataRefuse::Bound(_))));
    let reserved = server
        .store
        .data_put("session", at, "phux.own", Some(b"x"), Some(0));
    assert!(matches!(reserved, Err(DataRefuse::Reserved)));

    let value = vec![1; 64 * 1024];
    let mut host_hit = false;
    for place in 0..32u8 {
        let mut n = 0u32;
        loop {
            let key = format!("k{n}");
            let put = server
                .store
                .data_put("block", &[place], &key, Some(&value), Some(0));
            match put {
                Ok(_) => n += 1,
                Err(DataRefuse::Bound(why)) if why.contains("1 MiB") => break,
                Err(DataRefuse::Bound(why)) if why.contains("16 MiB") => {
                    host_hit = true;
                    break;
                }
                other => panic!("bound {place}.{n}: {other:?}"),
            }
        }
        if host_hit {
            break;
        }
    }
    assert!(host_hit, "the host bound was never hit");
}
