use super::{ShareAnswer, ShareRequest, entry, feed, handle, share_test_dir};

#[test]
fn a_second_command_reuses_the_open_store() {
    let dir = tempfile::tempdir_in(share_test_dir()).unwrap();
    let entries = [entry("notes", &dir.path().join("notes"))];
    let list = ShareRequest::Ls {
        prefix: String::new(),
    };
    let _ = feed(handle(
        true,
        &entries,
        dir.path(),
        "notes",
        list.clone(),
        "owner",
    ));
    let database = dir.path().join("share").join("notes.db");
    assert_eq!(super::super::store::opens_for(&database), 1);
    let _ = feed(handle(true, &entries, dir.path(), "notes", list, "owner"));
    assert_eq!(
        super::super::store::opens_for(&database),
        1,
        "a second command must not open the store again"
    );
}

#[test]
fn a_read_of_a_known_file_does_not_hash_it() {
    let dir = tempfile::tempdir_in(share_test_dir()).unwrap();
    let entries = [entry("notes", &dir.path().join("notes"))];
    let wrote = feed(handle(
        true,
        &entries,
        dir.path(),
        "notes",
        write("note", b"hello, share file"),
        "owner",
    ));
    let ShareAnswer::Write { sha256, rev, .. } = wrote else {
        panic!("{wrote:?}");
    };
    let before = super::super::store::full_reads();
    for _ in 0..2 {
        let answer = feed(handle(
            true,
            &entries,
            dir.path(),
            "notes",
            ShareRequest::Read {
                path: "note".to_owned(),
                offset: 0,
                max: 4,
            },
            "owner",
        ));
        let ShareAnswer::Read {
            data,
            sha256: got,
            rev: got_rev,
            size,
            ..
        } = answer
        else {
            panic!("{answer:?}");
        };
        assert_eq!(data, b"hell");
        assert_eq!(got, sha256);
        assert_eq!(got_rev, rev);
        assert_eq!(size, b"hello, share file".len() as u64);
    }
    assert_eq!(
        super::super::store::full_reads(),
        before,
        "returning a slice must not hash the file"
    );
}

#[test]
fn a_later_chunk_appends_instead_of_rewriting_the_upload() {
    let dir = tempfile::tempdir_in(share_test_dir()).unwrap();
    let root = dir.path().join("notes");
    let entries = [entry("notes", &root)];
    let id = Some("4a8ca9499da140a8900219469c5f2fa1");
    let send = |offset, data: &[u8], end| {
        feed(handle(
            true,
            &entries,
            dir.path(),
            "notes",
            ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: None,
                upload_id: id.map(str::to_owned),
                base_rev: None,
                offset,
                data: data.to_vec(),
                end,
            },
            "owner",
        ))
    };
    assert!(matches!(
        send(0, b"hello", false),
        ShareAnswer::Write { staged: true, .. }
    ));
    assert!(matches!(
        send(5, b"!!", false),
        ShareAnswer::Write {
            staged: true,
            size: 7,
            ..
        }
    ));
    let db = rusqlite::Connection::open(dir.path().join("share").join("notes.db")).unwrap();
    let blobs: i64 = db
        .query_row(
            "SELECT count(*) FROM staged_uploads WHERE length(bytes) > 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        blobs, 0,
        "a chunk must not rewrite the upload into the database"
    );
    let temps: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".phux-tmp-"))
        })
        .collect();
    assert_eq!(temps.len(), 1, "{temps:?}");
    assert_eq!(std::fs::read(&temps[0]).unwrap(), b"hello!!");
    let published = send(7, b"", true);
    let ShareAnswer::Write {
        staged: false,
        size: 7,
        ..
    } = published
    else {
        panic!("{published:?}");
    };
    assert_eq!(std::fs::read(root.join("note")).unwrap(), b"hello!!");
}

fn write(path: &str, data: &[u8]) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        base_rev: None,
        offset: 0,
        data: data.to_vec(),
        end: true,
    }
}
