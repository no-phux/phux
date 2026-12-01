use super::*;

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE meta (seq INTEGER NOT NULL);
             INSERT INTO meta (seq) VALUES (0);
             CREATE TABLE files (
               path TEXT PRIMARY KEY,
               rev INTEGER NOT NULL,
               sha256 TEXT NOT NULL,
               size INTEGER NOT NULL,
               mtime INTEGER NOT NULL,
               ino INTEGER NOT NULL
             );
             CREATE TABLE staging (
               path TEXT PRIMARY KEY,
               bytes BLOB NOT NULL,
               if_absent INTEGER NOT NULL
             );",
    )
    .unwrap();
    migrate(&conn).unwrap();
    conn
}

fn write(conn: &mut Connection, path: &str, actor: &str) {
    published(
        conn,
        "journal-test",
        &FileNote {
            path,
            sha256: "aa",
            size: 1,
            mtime: 0,
            mtime_ns: 0,
            ctime_ns: 0,
            ino: 1,
            actor,
        },
    )
    .unwrap();
}

fn read(conn: &mut Connection, after: u64, limit: u32) -> ShareAnswer {
    poll_read(conn, after, limit, &FeedLens::owner(), "notes").unwrap()
}

#[test]
fn retention_keeps_the_smaller_of_age_and_count() {
    assert_eq!(RETAIN_FOR.as_secs(), 7 * 24 * 60 * 60);
    assert_eq!(RETAIN_ROWS, 100_000);
    let mut conn = connection();
    for index in 1..=5 {
        write(&mut conn, &format!("f{index}"), "actor");
    }
    conn.execute("UPDATE changes SET ts = ?1 WHERE seq <= 2", [1])
        .unwrap();
    retain_count(&conn).unwrap();
    let aged: i64 = conn
        .query_row("SELECT COUNT(*) FROM changes WHERE seq <= 2", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(aged, 0, "rows older than seven days are deleted");
    conn.execute(
        "UPDATE changes SET seq = ?1 WHERE seq = 5",
        [RETAIN_ROWS + 5],
    )
    .unwrap();
    conn.execute("UPDATE meta SET seq = ?1", [RETAIN_ROWS + 5])
        .unwrap();
    retain_count(&conn).unwrap();
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM changes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 1, "seq <= head - 100000 is deleted");
}

#[test]
fn a_read_does_not_drop_aged_rows() {
    let mut conn = connection();
    write(&mut conn, "note", "actor");
    conn.execute(
        "UPDATE changes SET ts = ?1",
        [now_ms() - retain_ms() - 1_000],
    )
    .unwrap();
    let ShareAnswer::Changes { changes, .. } = read(&mut conn, 0, 10) else {
        panic!("a read must not retain, so the cursor is still live");
    };
    assert_eq!(changes.len(), 1);
    retain_count(&conn).unwrap();
    assert!(matches!(
        read(&mut conn, 0, 10),
        ShareAnswer::CursorExpired { oldest: 1 }
    ));
}

#[test]
fn a_read_does_not_wait_on_a_writer_lock() {
    let dir = std::env::temp_dir().join(format!(
        "phux-share-read-lock-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let database = dir.join("notes.db");
    let mut reader = crate::share::db::open(&database).unwrap();
    migrate(&reader).unwrap();
    write(&mut reader, "note", "actor");
    let writer = Connection::open(&database).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = std::time::Instant::now();
    let answer = poll_read(&mut reader, 0, 10, &FeedLens::owner(), "notes").unwrap();
    let elapsed = started.elapsed();
    writer.execute_batch("ROLLBACK").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        elapsed < Duration::from_millis(500),
        "a deferred read took {elapsed:?} while a writer held the lock"
    );
    assert!(matches!(answer, ShareAnswer::Changes { .. }));
}

#[test]
fn a_cursor_above_the_head_is_expired() {
    let mut conn = connection();
    write(&mut conn, "note", "actor");
    assert!(matches!(
        read(&mut conn, 50, 10),
        ShareAnswer::CursorExpired { .. }
    ));
}

#[test]
fn a_cursor_just_before_the_oldest_row_is_live() {
    let mut conn = connection();
    for name in ["a", "b", "c"] {
        write(&mut conn, name, "actor");
    }
    conn.execute("DELETE FROM changes WHERE seq = 1", [])
        .unwrap();
    let ShareAnswer::Changes { changes, .. } = read(&mut conn, 1, 10) else {
        panic!("the next row is still there");
    };
    assert_eq!(changes[0].seq, 2);
    assert!(matches!(
        read(&mut conn, 0, 10),
        ShareAnswer::CursorExpired { oldest: 2 }
    ));
}

#[test]
fn the_feed_drops_paths_outside_the_share() {
    let mut conn = connection();
    write(&mut conn, "note", "owner");
    let now = now_ms();
    for (seq, path) in [
        (2_i64, ".git/config"),
        (3, ".GIT/HEAD"),
        (4, "git~1/x"),
        (5, ".phux-share/secret"),
        (6, ".PHUX-SHARE"),
        (7, "../etc/passwd"),
        (8, "/etc/passwd"),
    ] {
        conn.execute(
            "INSERT INTO changes (seq, path, op, rev, sha256, size, actor_credential, ts)
                 VALUES (?1, ?2, 'create', 1, '', 0, 'intruder', ?3)",
            params![seq, path, now],
        )
        .unwrap();
    }
    conn.execute("UPDATE meta SET seq = 8", []).unwrap();
    let ShareAnswer::Changes { changes, cursor } = read(&mut conn, 1, 2) else {
        panic!("withheld page");
    };
    assert!(changes.is_empty(), "the page is only withheld paths");
    assert!(cursor >= 3, "a filtered page still advances the cursor");
    let ShareAnswer::Changes { changes, .. } = read(&mut conn, 0, 100) else {
        panic!("the real row is still inside the window");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "note");
    assert_eq!(changes[0].actor_credential, "owner");
    assert!(changes.iter().all(|change| {
        !change.path.contains(".git")
            && !change.path.to_ascii_lowercase().contains(".phux-share")
            && !change.path.starts_with('/')
            && !change.path.contains("..")
    }));
}

#[test]
fn limit_is_capped_at_the_feed_maximum() {
    let mut conn = connection();
    let extra = i64::from(MAX_SHARE_CHANGES) + 1;
    for seq in 1..=extra {
        conn.execute(
            "INSERT INTO changes (seq, path, op, rev, sha256, size, actor_credential, ts)
                 VALUES (?1, ?2, 'create', 1, 'aa', 1, 'actor', 1)",
            params![seq, format!("n{seq}")],
        )
        .unwrap();
    }
    conn.execute("UPDATE meta SET seq = ?1", [extra]).unwrap();
    let ShareAnswer::Changes { changes, .. } = read(&mut conn, 0, u32::MAX) else {
        panic!("rows");
    };
    assert_eq!(changes.len(), usize::try_from(MAX_SHARE_CHANGES).unwrap());
}

#[test]
fn a_scoped_reader_hides_other_paths_and_other_credentials() {
    let mut conn = connection();
    write(&mut conn, "a/one", "alice");
    write(&mut conn, "b/two", "bob");
    let lens = FeedLens::from_principal("alice", &["read@share:notes/a".to_owned()], false);
    let ShareAnswer::Changes { changes, .. } = poll_read(&mut conn, 0, 10, &lens, "notes").unwrap()
    else {
        panic!("scoped");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "a/one");
    assert_eq!(changes[0].actor_credential, "alice");
    let hidden = FeedLens::from_principal("carol", &["read@share:notes/a".to_owned()], false);
    let ShareAnswer::Changes { changes, .. } =
        poll_read(&mut conn, 0, 10, &hidden, "notes").unwrap()
    else {
        panic!("hidden actor");
    };
    assert_eq!(changes[0].actor_credential, "");
    let rw = FeedLens::from_principal("bob", &["rw@share:notes/b".to_owned()], false);
    let ShareAnswer::Changes { changes, .. } = poll_read(&mut conn, 0, 10, &rw, "notes").unwrap()
    else {
        panic!("rw");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "b/two");
    assert_eq!(changes[0].actor_credential, "bob");
    let none = FeedLens::from_principal("carol", &["read@share:other".to_owned()], false);
    let ShareAnswer::Changes { changes, .. } = poll_read(&mut conn, 0, 10, &none, "notes").unwrap()
    else {
        panic!("no grant");
    };
    assert!(changes.is_empty());
}

#[test]
fn a_hidden_row_does_not_skip_the_next_batch() {
    let mut conn = connection();
    let now = now_ms();
    for (seq, path, actor) in [
        (1_i64, "secret/hidden", "alice"),
        (2, "keep/a", "alice"),
        (3, "keep/b", "alice"),
        (4, "keep/c", "alice"),
    ] {
        conn.execute(
            "INSERT INTO changes (seq, path, op, rev, sha256, size, actor_credential, ts)
             VALUES (?1, ?2, 'create', 1, 'aa', 1, ?3, ?4)",
            params![seq, path, actor, now],
        )
        .unwrap();
    }
    conn.execute("UPDATE meta SET seq = 4", []).unwrap();
    let lens = FeedLens::from_principal("alice", &["read@share:notes/keep".to_owned()], false);
    let ShareAnswer::Changes { changes, cursor } =
        poll_read(&mut conn, 0, 2, &lens, "notes").unwrap()
    else {
        panic!("first page");
    };
    assert_eq!(
        changes.iter().map(|change| change.seq).collect::<Vec<_>>(),
        vec![2, 3]
    );
    assert_eq!(cursor, 3, "a full page must not consume the next row");
    let ShareAnswer::Changes { changes, .. } =
        poll_read(&mut conn, cursor, 2, &lens, "notes").unwrap()
    else {
        panic!("second page");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].seq, 4);
    assert_eq!(changes[0].path, "keep/c");
}

#[test]
fn an_unknown_principal_sees_nothing() {
    let mut conn = connection();
    write(&mut conn, "keep/a", "alice");
    let missing = FeedLens::from_principal("", &[], false);
    let ShareAnswer::Changes { changes, .. } =
        poll_read(&mut conn, 0, 10, &missing, "notes").unwrap()
    else {
        panic!("missing");
    };
    assert!(changes.is_empty(), "a missing principal sees nothing");
    let unknown = FeedLens::from_principal("carol", &["observe@host".to_owned()], false);
    let ShareAnswer::Changes { changes, .. } =
        poll_read(&mut conn, 0, 10, &unknown, "notes").unwrap()
    else {
        panic!("unknown");
    };
    assert!(changes.is_empty(), "an unknown principal sees nothing");
    let owner = FeedLens::from_principal("owner", &[], true);
    let ShareAnswer::Changes { changes, .. } =
        poll_read(&mut conn, 0, 10, &owner, "notes").unwrap()
    else {
        panic!("owner");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].actor_credential, "alice");
}

#[test]
fn a_poke_does_not_rewind_the_head() {
    note_head("gamma", 10);
    poke("gamma", 4);
    assert_eq!(wake("gamma").head(), 10);
    poke("gamma", 12);
    assert_eq!(wake("gamma").head(), 12);
}

#[test]
fn poking_one_share_does_not_move_another_share_s_head() {
    note_head("alpha", 1);
    note_head("beta", 4);
    poke("alpha", 2);
    assert_eq!(wake("alpha").head(), 2);
    assert_eq!(wake("beta").head(), 4);
    assert!(!std::ptr::eq(wake("alpha").as_ref(), wake("beta").as_ref()));
}
