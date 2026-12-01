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
