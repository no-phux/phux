use super::{ShareRequest, entry, feed, handle, share_test_dir};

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
