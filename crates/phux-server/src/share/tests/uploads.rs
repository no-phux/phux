use super::{ShareAnswer, ShareCode, ShareRequest, entry, feed, handle, share_test_dir};

const A: &str = "4a8ca9499da140a8900219469c5f2fa1";
const B: &str = "bbac836e51c542468dcf907cbc7919cb";
const FORBIDDEN: ShareAnswer = ShareAnswer::Error {
    code: ShareCode::Forbidden,
    detail: None,
    current_rev: None,
    current_sha: None,
};

struct Shares {
    dir: tempfile::TempDir,
    entries: [phux_config::ShareEntry; 2],
}

impl Shares {
    fn new() -> Self {
        let dir = tempfile::tempdir_in(share_test_dir()).unwrap();
        let entries = ["notes", "other"].map(|name| entry(name, &dir.path().join(name)));
        Self { dir, entries }
    }

    // A new store/DB connection for every request, as in CLI dispatch.
    fn request(&self, share: &str, actor: &str, request: ShareRequest) -> ShareAnswer {
        feed(handle(
            true,
            &self.entries,
            self.dir.path(),
            share,
            request,
            actor,
        ))
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.dir.path().join("notes").join(path)).unwrap()
    }
}

fn chunk(path: &str, id: Option<&str>, offset: u64, data: &[u8], end: bool) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: id.map(str::to_owned),
        base_rev: None,
        offset,
        data: data.to_vec(),
        end,
    }
}

fn assert_write(answer: &ShareAnswer, expected_staged: bool) {
    assert!(
        matches!(answer, ShareAnswer::Write { staged, .. } if *staged == expected_staged),
        "{answer:?}"
    );
}

#[test]
fn overlapping_uploads_from_the_same_owner_keep_their_own_bytes() {
    let shares = Shares::new();
    let write = |id, offset, data: &[u8], end| {
        shares.request("notes", "", chunk("note", id, offset, data, end))
    };
    assert_write(&write(Some(A), 0, b"aa", false), true);
    assert_write(&write(Some(B), 0, b"bb", false), true);
    assert_write(&write(None, 0, b"whole", true), false);
    assert_eq!(shares.read("note"), b"whole");
    assert_write(&write(Some(A), 2, b"11", true), false);
    assert_eq!(shares.read("note"), b"aa11");
    assert_eq!(write(Some(A), 2, b"11", true), FORBIDDEN);
    assert_write(&write(Some(B), 2, b"22", true), false);
    assert_eq!(shares.read("note"), b"bb22");
}

#[test]
fn continuation_requires_matching_principal_share_path_and_upload() {
    let shares = Shares::new();
    assert_write(
        &shares.request("notes", "owner-a", chunk("note", Some(A), 0, b"aa", false)),
        true,
    );
    for (share, actor, path, id) in [
        ("notes", "owner-b", "note", Some(A)),
        ("other", "owner-a", "note", Some(A)),
        ("notes", "owner-a", "other", Some(A)),
        ("notes", "owner-a", "note", Some(B)),
        ("notes", "owner-a", "note", None),
        ("notes", "owner-a", "note", Some("")),
    ] {
        assert_eq!(
            shares.request(share, actor, chunk(path, id, 2, b"11", true)),
            FORBIDDEN
        );
    }
    assert_eq!(
        shares.request("notes", "owner-a", chunk("note", None, 0, b"11", false)),
        FORBIDDEN
    );
    assert_write(
        &shares.request("notes", "owner-a", chunk("note", Some(A), 2, b"11", true)),
        false,
    );
    assert_eq!(shares.read("note"), b"aa11");
}

#[test]
fn a_failed_publish_and_a_remove_do_not_clear_other_stages() {
    let shares = Shares::new();
    let write = |id, offset, data: &[u8], end| {
        shares.request("notes", "", chunk("note", id, offset, data, end))
    };
    assert_write(&write(None, 0, b"old", true), false);
    let mut first = chunk("note", Some(A), 0, b"aa", false);
    let ShareRequest::Write { if_absent, .. } = &mut first else {
        unreachable!()
    };
    *if_absent = true;
    assert_write(&shares.request("notes", "", first), true);
    assert_write(&write(Some(B), 0, b"bb", false), true);
    assert_eq!(write(Some(A), 2, b"11", true), FORBIDDEN);
    assert_eq!(shares.read("note"), b"old");
    let removed = shares.request(
        "notes",
        "",
        ShareRequest::Rm {
            path: "note".to_owned(),
            base_rev: None,
        },
    );
    assert!(matches!(removed, ShareAnswer::Removed { .. }));
    assert_eq!(write(Some(A), 2, b"11", true), FORBIDDEN);
    assert_write(&write(Some(B), 2, b"22", true), false);
    assert_eq!(shares.read("note"), b"bb22");
}

#[test]
fn legacy_unattached_stages_cannot_be_resumed() {
    let shares = Shares::new();
    let dir = shares.dir.path().join("share");
    std::fs::create_dir(&dir).unwrap();
    let database = dir.join("notes.db");
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch(
        "CREATE TABLE staging (path TEXT PRIMARY KEY, bytes BLOB, if_absent INTEGER);
        INSERT INTO staging VALUES ('note', X'6161', 0);",
    )
    .unwrap();
    drop(db);
    let answer = shares.request("notes", "", chunk("note", Some(A), 2, b"11", true));
    assert_eq!(answer, FORBIDDEN);
    let db = rusqlite::Connection::open(&database).unwrap();
    let legacy_tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = 'staging'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(legacy_tables, 0);
    assert!(!shares.dir.path().join("notes/note").exists());
}

#[test]
fn terminal_idempotency_is_scoped_but_does_not_depend_on_upload_id() {
    let shares = Shares::new();
    let write = |actor, path, id, offset, data: &[u8], end| {
        let mut request = chunk(path, id, offset, data, end);
        let ShareRequest::Write {
            idempotency_key, ..
        } = &mut request
        else {
            unreachable!()
        };
        *idempotency_key = Some("retry".to_owned());
        shares.request("notes", actor, request)
    };
    assert_write(&write("owner-a", "note", Some(A), 0, b"aa", false), true);
    let published = write("owner-a", "note", Some(A), 2, b"11", true);
    assert_write(&published, false);
    assert_eq!(
        write("owner-a", "note", Some(B), 0, b"bb", false),
        published
    );
    assert_eq!(shares.read("note"), b"aa11");
    assert_write(&write("owner-a", "other", None, 0, b"other", true), false);
    let one_shot = write("owner-b", "note", None, 0, b"new", true);
    assert_write(&one_shot, false);
    assert_eq!(write("owner-b", "note", None, 0, b"repeat", true), one_shot);
    assert_eq!(shares.read("note"), b"new");
    assert_eq!(shares.read("other"), b"other");
}
