//! Portable lexical checks for a share prefix.
//!
//! TODO(S04): switch this module to `phux-beneath` once that crate lands.
//! Until then this is a minimal in-crate copy of the portable checks in
//! `phux-git`'s `checkout/beneath.rs` (`relative`, `is_dotgit`). `a//b`,
//! `a/./b`, and a trailing `/` are refused rather than normalized. phux-protocol
//! does not depend on phux-git.

use super::MAX_SHARE_PREFIX_BYTES;

/// Why a prefix is not a canonical relative path inside one share folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrefixFault {
    /// A C0 control, DEL, or C1 control, including NUL.
    Control,
    /// Longer than [`MAX_SHARE_PREFIX_BYTES`].
    TooLong,
    /// Begins at the filesystem root.
    Absolute,
    /// A `..` component.
    DotDot,
    /// A component that names `.git` under a spelling a case-insensitive or
    /// Unicode-ignoring filesystem resolves to it.
    DotGit,
    /// A spelling that is not already canonical: an empty component (`a//b`),
    /// a `.` component (`a/./b`), or a trailing `/`.
    NonCanonical,
}

/// The share root (an empty prefix) or one canonical relative path.
pub(super) fn check_prefix(path: &str) -> Result<(), PrefixFault> {
    if path.is_empty() {
        return Ok(());
    }
    if path.chars().any(is_control_char) {
        return Err(PrefixFault::Control);
    }
    if path.len() > MAX_SHARE_PREFIX_BYTES {
        return Err(PrefixFault::TooLong);
    }
    if path.starts_with('/') {
        return Err(PrefixFault::Absolute);
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." {
            return Err(PrefixFault::NonCanonical);
        }
        if component == ".." {
            return Err(PrefixFault::DotDot);
        }
        if is_dotgit(component) {
            return Err(PrefixFault::DotGit);
        }
    }
    Ok(())
}

/// Whether `name` resolves to `.git` on some filesystem: ASCII case folded,
/// the code points HFS+ ignores removed, and the trailing dots and spaces
/// NTFS drops trimmed; `git~1` is NTFS's short name for it.
///
/// Same rule as `phux-git`'s `checkout/beneath.rs`.
pub(super) fn is_dotgit(name: &str) -> bool {
    let folded: String = name
        .chars()
        .filter(|c| !is_hfs_ignorable(*c))
        .collect::<String>()
        .to_ascii_lowercase();
    let trimmed = folded.trim_end_matches(['.', ' ']);
    trimmed == ".git" || trimmed == "git~1"
}

/// C0 (`U+0000`..=`U+001F`), DEL (`U+007F`), and C1 (`U+0080`..=`U+009F`).
const fn is_control_char(c: char) -> bool {
    matches!(c, '\u{0000}'..='\u{001F}' | '\u{007F}' | '\u{0080}'..='\u{009F}')
}

/// The code points HFS+ drops when comparing names (Git's `next_hfs_char`).
const fn is_hfs_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
