use super::{PrefixFault, check_prefix, is_dotgit};

#[test]
fn every_spelling_of_dotgit_is_refused() {
    for name in [
        ".git",
        ".GIT",
        ".Git.",
        ".git ",
        ".git. .",
        "git~1",
        "GIT~1",
        ".g\u{200c}it",
        "\u{feff}.git",
        ".gi\u{206f}t",
    ] {
        assert!(is_dotgit(name), "{name:?}");
        assert_eq!(
            check_prefix(&format!("src/{name}/config")),
            Err(PrefixFault::DotGit),
            "{name:?}"
        );
    }
    for name in [".github", ".gitignore", "git", ".gitx", "dotgit"] {
        assert!(!is_dotgit(name), "{name:?}");
        assert_eq!(check_prefix(name), Ok(()), "{name:?}");
    }
}

#[test]
fn non_canonical_spellings_are_refused_rather_than_normalized() {
    for path in ["a//b", "a/./b", "a/", "./a", "a/.", ".", "a//"] {
        assert_eq!(
            check_prefix(path),
            Err(PrefixFault::NonCanonical),
            "{path:?}"
        );
    }
    assert_eq!(check_prefix("a/b"), Ok(()));
    assert_eq!(check_prefix(""), Ok(()));
}

#[test]
fn control_characters_cannot_reach_a_grant() {
    for path in [
        "a/\u{0}b",
        "a/\nb",
        "a/\u{1b}b",
        "a/\u{1f}b",
        "a/\u{7f}b",
        "a/\u{80}b",
        "a/\u{85}b",
        "a/\u{9f}b",
    ] {
        assert_eq!(check_prefix(path), Err(PrefixFault::Control), "{path:?}");
    }
    assert_eq!(check_prefix("a/\u{a0}b"), Ok(()));
}
