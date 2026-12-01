//! Log, diff, read, and stage accept `src/` and `a//b`.

use super::*;

#[test]
fn log_diff_read_and_stage_collapse_a_slash_and_a_double_slash() {
    let dir = repo("collapse");
    write(&dir, "src/file.txt", "src\n");
    write(&dir, "a/b", "ab\n");
    commit(&dir, "base");
    let checkout = Checkout::open(&dir).unwrap();

    // The public check stays strict. The operations collapse before it.
    assert!(matches!(
        relative("src/"),
        Err(CheckoutError::InvalidPath(_))
    ));
    assert!(matches!(
        relative("a//b"),
        Err(CheckoutError::InvalidPath(_))
    ));
    assert!(matches!(
        relative("a/./b"),
        Err(CheckoutError::InvalidPath(_))
    ));

    let by_src = checkout.log(0, 10, Some("src/")).unwrap();
    assert!(by_src.commits.iter().any(|commit| commit.subject == "base"));
    let by_ab = checkout.log(0, 10, Some("a//b")).unwrap();
    assert!(by_ab.commits.iter().any(|commit| commit.subject == "base"));
    let by_dot = checkout.log(0, 10, Some("a/./b")).unwrap();
    assert!(by_dot.commits.iter().any(|commit| commit.subject == "base"));

    write(&dir, "src/file.txt", "src\nmore\n");
    write(&dir, "a/b", "ab\nmore\n");
    let src_diff = checkout.diff("src/", Area::Unstaged).unwrap();
    assert!(src_diff.text.contains("src/file.txt"), "{}", src_diff.text);
    let ab_diff = checkout.diff("a//b", Area::Unstaged).unwrap();
    assert!(ab_diff.text.contains("+more"), "{}", ab_diff.text);

    assert_eq!(checkout.read("a//b", 0).unwrap().text, "ab\nmore\n");
    assert_eq!(
        checkout.read("src/file.txt", 0).unwrap().text,
        "src\nmore\n"
    );
    assert!(matches!(
        checkout.read("src/", 0),
        Err(CheckoutError::NotFound(_))
    ));

    checkout
        .stage(&["src/".to_owned(), "a//b".to_owned()])
        .unwrap();
    let snapshot = checkout.status().unwrap();
    change(&snapshot, Area::Staged, "src/file.txt");
    change(&snapshot, Area::Staged, "a/b");
    assert_collapsed_paths_still_refuse(&checkout);
}

fn assert_collapsed_paths_still_refuse(checkout: &Checkout) {
    for path in [
        "../x",
        "/etc/passwd",
        "./a",
        "a/../b",
        "a/\0b",
        ".git/config",
    ] {
        assert!(
            matches!(
                checkout.log(0, 1, Some(path)),
                Err(CheckoutError::InvalidPath(_))
            ),
            "{path:?}"
        );
        assert!(
            matches!(checkout.read(path, 0), Err(CheckoutError::InvalidPath(_))),
            "{path:?}"
        );
        assert!(
            matches!(
                checkout.diff(path, Area::Unstaged),
                Err(CheckoutError::InvalidPath(_))
            ),
            "{path:?}"
        );
        assert!(
            matches!(
                checkout.stage(&[path.to_owned()]),
                Err(CheckoutError::InvalidPath(_))
            ),
            "{path:?}"
        );
    }
}
