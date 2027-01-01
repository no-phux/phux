use super::*;

/// The listing of Git is the same after the second edit.
#[test]
fn a_stamp_is_another_after_every_write_and_the_same_without_one() {
    let dir = repo("stamp");
    write(&dir, "a", "one\n");
    commit(&dir, "base");
    let now = || stamp(Some(&dir), None);
    let file = || stamp(Some(&dir), Some(Path::new("a")));
    let mut seen = vec![now()];
    assert_eq!(now(), seen[0]);
    for text in ["two\n", "three\n"] {
        let before = file();
        write(&dir, "a", text);
        assert_ne!(file(), before);
        seen.push(now());
    }
    git(&dir, &["checkout", "-q", "-b", "side"]);
    seen.push(now());
    let states: std::collections::HashSet<_> = seen.iter().collect();
    assert_eq!(states.len(), 4, "{seen:?}");
    assert_eq!(file(), stamp(None, Some(&dir.join("a"))));
}
