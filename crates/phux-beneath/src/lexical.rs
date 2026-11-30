//! A slash-separated path that does not leave its directory.

use crate::error::Error;

/// Most bytes [`relative`] accepts. A longer text is refused, not truncated.
pub const MAX_PATH_BYTES: usize = 4096;

/// A path [`relative`] accepted. The text is unchanged: nothing was
/// collapsed or rewritten.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelPath {
    raw: String,
}

impl RelPath {
    /// The path as it was checked, including its slashes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// The plain components, in order. None is empty, `.`, or `..`.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.raw.split('/')
    }

    /// The last component.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.raw.rsplit('/').next().unwrap_or(self.raw.as_str())
    }

    /// The path without its last component.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        let (parent, _) = self.raw.rsplit_once('/')?;
        relative(parent).ok()
    }
}

impl AsRef<str> for RelPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

/// A directory-relative path: non-empty, plain components only, nothing
/// that names `.git`.
///
/// `a//b`, `a/./b`, and a trailing `a/` are refused. They are not rewritten
/// into `a/b` or `a`.
///
/// # Errors
///
/// [`Error::Invalid`] when `path` is empty, too long, absolute, contains
/// NUL, or has a component that is empty, `.`, `..`, or `.git`.
pub fn relative(path: &str) -> Result<RelPath, Error> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.contains('\0') {
        return Err(Error::invalid(path, "is not a path inside this directory"));
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains("//") {
        return Err(Error::invalid(
            path,
            "is not a plain path inside this directory",
        ));
    }
    let mut count = 0;
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(Error::invalid(
                path,
                "is not a plain path inside this directory",
            ));
        }
        if is_dotgit(component) {
            return Err(Error::invalid(path, "is inside .git"));
        }
        count += 1;
    }
    if count == 0 {
        return Err(Error::invalid(path, "is not a path inside this directory"));
    }
    Ok(RelPath {
        raw: path.to_owned(),
    })
}

/// Whether `name` resolves to `.git` on some filesystem: ASCII case folded,
/// the code points HFS+ ignores removed, and the trailing dots and spaces
/// NTFS drops trimmed. `git~1` is NTFS's short name for it.
#[must_use]
pub fn is_dotgit(name: &str) -> bool {
    let folded: String = name
        .chars()
        .filter(|c| !is_hfs_ignorable(*c))
        .collect::<String>()
        .to_ascii_lowercase();
    let trimmed = folded.trim_end_matches(['.', ' ']);
    trimmed == ".git" || trimmed == "git~1"
}

/// The code points HFS+ drops when comparing names (Git's `next_hfs_char`).
pub(crate) const fn is_hfs_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'
    )
}

/// ASCII case fold plus the characters HFS+ ignores, for a reserved-name
/// or containment comparison on a case-insensitive volume such as APFS.
pub(crate) fn fold_component(name: &str) -> String {
    name.chars()
        .filter(|c| !is_hfs_ignorable(*c))
        .collect::<String>()
        .to_ascii_lowercase()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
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
            assert!(relative(&format!("src/{name}/config")).is_err(), "{name:?}");
        }
        for name in [".github", ".gitignore", "git", ".gitx", "dotgit"] {
            assert!(!is_dotgit(name), "{name:?}");
        }
    }

    #[test]
    fn collapsed_forms_are_refused() {
        for path in ["a//b", "a/./b", "a/", "./a", "a/../b", "/a", "", "a/b/"] {
            assert!(relative(path).is_err(), "{path:?}");
        }
        assert_eq!(relative("src/main.rs").unwrap().as_str(), "src/main.rs");
    }

    #[test]
    fn nul_and_overlong_paths_are_refused() {
        assert!(relative("a/\0b").is_err());
        let long = format!("a/{}", "b".repeat(MAX_PATH_BYTES));
        assert!(long.len() > MAX_PATH_BYTES);
        assert!(relative(&long).is_err());
    }
}
