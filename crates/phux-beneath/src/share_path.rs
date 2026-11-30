//! A share-relative path: a [`RelPath`] that also refuses control
//! characters and the names the store uses for its own files.

use std::path::{Component, Path};

use crate::error::Error;
use crate::lexical::{RelPath, fold_component, is_dotgit, relative};

/// The directory name the store does not hand to callers. Compared after
/// case folding, so `.PHUX-SHARE` is the same name on APFS.
const RESERVED_DIR: &str = ".phux-share";
/// Prefix of a temporary file created in the destination's parent. Compared
/// after case folding.
const TEMP_PREFIX: &str = ".phux-tmp-";

/// One path inside a share. Containment is by component, not by string
/// prefix: a grant on `a` covers `a/b` and does not cover `ab/x`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SharePath {
    rel: RelPath,
}

impl SharePath {
    /// Check `path` as a share-relative path.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when [`relative`] would refuse it, when it
    /// contains a control character, or when a component is a reserved name
    /// after case folding.
    pub fn parse(path: &str) -> Result<Self, Error> {
        if path.chars().any(char::is_control) {
            return Err(Error::invalid(path, "contains a control character"));
        }
        let rel = relative(path)?;
        for component in rel.components() {
            if reserved(component) {
                return Err(Error::invalid(path, "uses a reserved name"));
            }
        }
        Ok(Self { rel })
    }

    /// The checked relative path.
    #[must_use]
    pub const fn as_rel(&self) -> &RelPath {
        &self.rel
    }

    /// The path text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.rel.as_str()
    }

    /// Whether `path` is strictly inside this directory grant.
    ///
    /// Components are compared after ASCII case folding and HFS-ignorable
    /// characters are removed, so on APFS a grant on `a` covers `A/b`. A
    /// grant on `a` does not cover `ab/x`, and does not cover `a` itself.
    #[must_use]
    pub fn contains(&self, path: &Self) -> bool {
        let grant: Vec<String> = self.rel.components().map(fold_component).collect();
        let child: Vec<String> = path.rel.components().map(fold_component).collect();
        child.len() > grant.len() && child[..grant.len()] == grant[..]
    }
}

/// Both paths sit strictly inside `grant`. A move has to pass this for its
/// source and its destination.
#[must_use]
pub fn both_contained(grant: &SharePath, source: &SharePath, destination: &SharePath) -> bool {
    grant.contains(source) && grant.contains(destination)
}

fn reserved(component: &str) -> bool {
    let folded = fold_component(component);
    let trimmed = folded.trim_end_matches(['.', ' ']);
    trimmed == RESERVED_DIR || trimmed.starts_with(TEMP_PREFIX)
}

/// Whether `path` may be a share's root directory.
///
/// Refuses the filesystem root, `home` itself, and any path with a `.git`
/// component. `home` is the caller's home directory, when it knows one.
///
/// # Errors
///
/// [`Error::Invalid`] for a root that is not allowed.
pub fn validate_share_root(path: &Path, home: Option<&Path>) -> Result<(), Error> {
    let text = path_text(path);
    if !path.is_absolute() {
        return Err(Error::invalid(text, "is not an absolute path"));
    }
    let mut normal = 0;
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => {
                normal += 1;
                let Some(name) = name.to_str() else {
                    return Err(Error::invalid(text, "is not UTF-8"));
                };
                if name.chars().any(char::is_control) || is_dotgit(name) {
                    return Err(Error::invalid(text, "is inside .git"));
                }
            }
            _ => return Err(Error::invalid(text, "is not a plain absolute path")),
        }
    }
    if normal == 0 {
        return Err(Error::invalid(text, "is the filesystem root"));
    }
    if let Some(home) = home
        && same_path(path, home)
    {
        return Err(Error::invalid(text, "is the home directory"));
    }
    Ok(())
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn same_path(left: &Path, right: &Path) -> bool {
    let left = left.canonicalize().unwrap_or_else(|_| left.to_path_buf());
    let right = right.canonicalize().unwrap_or_else(|_| right.to_path_buf());
    left == right
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reserved_names_fold_case() {
        for path in [
            ".phux-share",
            ".PHUX-SHARE",
            "notes/.phux-share",
            ".phux-tmp-1",
            "dir/.PHUX-TMP-9",
            "a/.phux-share.",
            // Same fold as `is_dotgit`: HFS-ignorable code points are dropped.
            ".phux-\u{200c}share",
            "\u{feff}.phux-share",
            ".phux-share\u{206f}",
            ".PHUX-\u{200c}SHARE",
        ] {
            assert!(SharePath::parse(path).is_err(), "{path}");
        }
        assert!(SharePath::parse("notes/today").is_ok());
    }

    #[test]
    fn control_characters_are_refused() {
        assert!(SharePath::parse("a/\nb").is_err());
        assert!(SharePath::parse("a/\u{7f}b").is_err());
    }

    #[test]
    fn a_grant_on_a_does_not_cover_ab() {
        let grant = SharePath::parse("a").unwrap();
        assert!(grant.contains(&SharePath::parse("a/b").unwrap()));
        assert!(grant.contains(&SharePath::parse("A/B/c").unwrap()));
        assert!(!grant.contains(&SharePath::parse("ab/x").unwrap()));
        assert!(!grant.contains(&SharePath::parse("a").unwrap()));
        assert!(!grant.contains(&SharePath::parse("b/a").unwrap()));
    }

    #[test]
    fn a_move_must_contain_both_paths() {
        let grant = SharePath::parse("notes").unwrap();
        let source = SharePath::parse("notes/a").unwrap();
        let inside = SharePath::parse("notes/b").unwrap();
        let outside = SharePath::parse("other/b").unwrap();
        assert!(both_contained(&grant, &source, &inside));
        assert!(!both_contained(&grant, &source, &outside));
    }

    #[test]
    fn the_root_home_and_dotgit_are_refused() {
        assert!(validate_share_root(Path::new("/"), None).is_err());
        assert!(validate_share_root(Path::new("/tmp/repo/.git/objects"), None).is_err());
        assert!(validate_share_root(Path::new("relative"), None).is_err());
        let home = Path::new("/home/example");
        assert!(validate_share_root(home, Some(home)).is_err());
        assert!(validate_share_root(Path::new("/home/example/shares/notes"), Some(home)).is_ok());
    }
}
