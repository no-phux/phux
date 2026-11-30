//! Directory-relative paths. Pure Rust, so this builds for wasm.
//!
//! [`relative`] accepts only a non-empty slash-separated path of plain
//! components. It refuses `..`, a leading `/`, `a//b`, `a/./b`, a trailing
//! `/`, NUL, and any component that names `.git`. It does not rewrite the
//! path. [`SharePath::parse`] adds the share rules: control characters, and
//! `.phux-share` after the same fold [`is_dotgit`] uses.

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Most bytes [`relative`] accepts. A longer text is refused, not truncated.
pub const MAX_PATH_BYTES: usize = 4096;

/// Why a path text was refused. The walk that opens a checked path has its
/// own error type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    why: &'static str,
}

impl PathError {
    const fn new(why: &'static str) -> Self {
        Self { why }
    }

    /// The short reason, with no path of its own.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        self.why
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.why)
    }
}

impl std::error::Error for PathError {}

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
/// [`PathError`] when `path` is empty, too long, absolute, contains NUL, or
/// has a component that is empty, `.`, `..`, or `.git`.
pub fn relative(path: &str) -> Result<RelPath, PathError> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.contains('\0') {
        return Err(PathError::new("is not a path inside this directory"));
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains("//") {
        return Err(PathError::new("is not a plain path inside this directory"));
    }
    let mut count = 0;
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(PathError::new("is not a plain path inside this directory"));
        }
        if is_dotgit(component) {
            return Err(PathError::new("is inside .git"));
        }
        count += 1;
    }
    if count == 0 {
        return Err(PathError::new("is not a path inside this directory"));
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
    let key = component_key(name);
    key == ".git" || key == "git~1"
}

/// Why a grant prefix is not a canonical relative path inside one share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrefixFault {
    /// A C0 control, DEL, or C1 control, including NUL.
    Control,
    /// Longer than [`MAX_PATH_BYTES`].
    TooLong,
    /// Begins at the filesystem root.
    Absolute,
    /// A `..` component.
    DotDot,
    /// A component that names `.git`.
    DotGit,
    /// `a//b`, `a/./b`, or a trailing `/`.
    NonCanonical,
}

/// The share root (an empty prefix) or one canonical relative path.
///
/// This is the grant-prefix check. It uses [`is_dotgit`] and refuses
/// control characters. It does not rewrite the text.
pub(super) fn check_prefix(path: &str) -> Result<(), PrefixFault> {
    if path.is_empty() {
        return Ok(());
    }
    if path.chars().any(is_c0_del_or_c1) {
        return Err(PrefixFault::Control);
    }
    if path.len() > MAX_PATH_BYTES {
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

/// C0 (`U+0000`..=`U+001F`), DEL (`U+007F`), and C1 (`U+0080`..=`U+009F`).
const fn is_c0_del_or_c1(c: char) -> bool {
    matches!(c, '\u{0000}'..='\u{001F}' | '\u{007F}' | '\u{0080}'..='\u{009F}')
}

/// The code points HFS+ drops when comparing names (Git's `next_hfs_char`).
const fn is_hfs_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'
    )
}

/// ASCII case fold plus the characters HFS+ ignores, for a reserved-name
/// or containment comparison on a case-insensitive volume such as APFS.
fn fold_component(name: &str) -> String {
    name.chars()
        .filter(|c| !is_hfs_ignorable(*c))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Comparison key for a reserved or excluded name: ASCII case folded, HFS+
/// ignorable code points removed, trailing dots and spaces trimmed.
#[must_use]
pub fn component_key(name: &str) -> String {
    fold_component(name).trim_end_matches(['.', ' ']).to_owned()
}

/// Names a share lists and does not read or write, unless the config
/// replaces the list. Compared with [`component_key`].
pub const DEFAULT_EXCLUDES: &[&str] = &[".git", ".env", "node_modules", ".venv", "target"];

/// Whether `name` is one of `excludes` after [`component_key`].
#[must_use]
pub fn is_excluded_name(name: &str, excludes: &[impl AsRef<str>]) -> bool {
    let key = component_key(name);
    !key.is_empty()
        && excludes
            .iter()
            .any(|item| component_key(item.as_ref()) == key)
}

/// Whether any component of `path` is excluded.
#[must_use]
pub fn path_is_excluded(path: &SharePath, excludes: &[impl AsRef<str>]) -> bool {
    path.as_rel()
        .components()
        .any(|component| is_excluded_name(component, excludes))
}

/// A name the store keeps for itself (`.phux-share`, `.phux-tmp-`), after
/// [`component_key`]. Listings hide these. Excludes are not store names:
/// a listing still shows them.
#[must_use]
pub fn is_store_component(name: &str) -> bool {
    let key = component_key(name);
    key == RESERVED_DIR || key.starts_with(TEMP_PREFIX)
}

/// Whether `name` is a publish temporary (`.phux-tmp-…`) after [`component_key`].
#[must_use]
pub fn is_temp_component(name: &str) -> bool {
    component_key(name).starts_with(TEMP_PREFIX)
}

/// The directory name the store does not hand to callers. Compared after
/// case folding, so `.PHUX-SHARE` is the same name on APFS.
const RESERVED_DIR: &str = ".phux-share";
/// Prefix of a temporary file created in the destination's parent.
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
    /// `.phux-share` is reserved after the same fold as [`is_dotgit`]:
    /// ASCII case, HFS-ignorable code points removed, trailing dots and
    /// spaces trimmed.
    ///
    /// # Errors
    ///
    /// [`PathError`] when [`relative`] would refuse it, when it contains a
    /// control character, or when a component is a reserved name.
    pub fn parse(path: &str) -> Result<Self, PathError> {
        if path.chars().any(char::is_control) {
            return Err(PathError::new("contains a control character"));
        }
        let rel = relative(path)?;
        for component in rel.components() {
            if reserved(component) {
                return Err(PathError::new("uses a reserved name"));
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
    /// Components are compared as exact bytes. Case folding is only for
    /// refusals ([`is_dotgit`], reserved names). A grant on `a` covers
    /// `a/b` and does not cover `A/b` or `ab/x`, and does not cover `a`
    /// itself.
    #[must_use]
    pub fn contains(&self, path: &Self) -> bool {
        let mut child = path.rel.components();
        for component in self.rel.components() {
            if child.next() != Some(component) {
                return false;
            }
        }
        child.next().is_some()
    }
}

/// Both paths sit strictly inside `grant`. A move has to pass this for its
/// source and its destination.
#[must_use]
pub fn both_contained(grant: &SharePath, source: &SharePath, destination: &SharePath) -> bool {
    grant.contains(source) && grant.contains(destination)
}

fn reserved(component: &str) -> bool {
    is_store_component(component)
}

/// Whether `path` may be a share's root directory.
///
/// The check uses the canonical path, so a symlink or `..` that lands on a
/// refused directory is refused too. Refused: the filesystem root, `home`
/// and its parents (`/home`, `/Users`, case-folded, and whatever `home`
/// actually sits under), system directories, and any `.git` component.
/// A directory under `/home` or `/Users`, such as
/// `/home/example/shares/notes`, is allowed. `home` is the caller's home
/// directory, when it knows one.
///
/// # Errors
///
/// [`PathError`] for a root that is not allowed.
pub fn validate_share_root(path: &Path, home: Option<&Path>) -> Result<(), PathError> {
    if !path.is_absolute() {
        return Err(PathError::new("is not an absolute path"));
    }
    let path = canonical_share_root(path);
    if is_filesystem_root(&path) {
        return Err(PathError::new("is the filesystem root"));
    }
    for component in path.components() {
        let Component::Normal(name) = component else {
            continue;
        };
        let Some(name) = name.to_str() else {
            return Err(PathError::new("is not UTF-8"));
        };
        if name.chars().any(char::is_control) || is_dotgit(name) {
            return Err(PathError::new("is inside .git"));
        }
    }
    if is_system_path(&path) {
        return Err(PathError::new("is a system directory"));
    }
    if is_known_home_parent(&path) {
        return Err(PathError::new("is /home or /Users"));
    }
    if is_home_or_parent(&path, home) {
        return Err(PathError::new("is the home directory"));
    }
    Ok(())
}

/// `path` with symlinks and `..` resolved. A missing tail stays on the
/// canonical existing ancestor.
fn canonical_share_root(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    let mut missing = Vec::new();
    let mut cursor = path.to_path_buf();
    loop {
        if cursor.exists()
            && let Ok(base) = cursor.canonicalize()
        {
            let mut out = base;
            for part in missing.iter().rev() {
                if part == ".." {
                    out.pop();
                } else if part != "." {
                    out.push(part);
                }
            }
            return out;
        }
        let Some(name) = cursor.file_name().map(std::ffi::OsStr::to_os_string) else {
            return path.to_path_buf();
        };
        missing.push(name);
        if !cursor.pop() {
            return path.to_path_buf();
        }
    }
}

fn is_filesystem_root(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, Component::RootDir | Component::Prefix(_)))
}

fn is_home_or_parent(path: &Path, home: Option<&Path>) -> bool {
    if is_known_home_parent(path) {
        return true;
    }
    let Some(home) = home else {
        return false;
    };
    let home = canonical_share_root(home);
    path == home || home.starts_with(path)
}

fn is_known_home_parent(path: &Path) -> bool {
    let mut names = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir | Component::Prefix(_) => {}
            Component::Normal(name) => {
                let Some(name) = name.to_str() else {
                    return false;
                };
                names.push(component_key(name));
            }
            _ => return false,
        }
    }
    names.len() == 1 && (names[0] == "home" || names[0] == "users")
}

fn is_system_path(path: &Path) -> bool {
    #[cfg(unix)]
    {
        const ROOTS: &[&str] = &[
            "/etc", "/usr", "/bin", "/sbin", "/var", "/System", "/Library", "/private", "/proc",
            "/sys", "/dev", "/boot",
        ];
        ROOTS
            .iter()
            .any(|root| path == Path::new(root) || path.starts_with(root))
    }
    #[cfg(windows)]
    {
        let first = path.components().find_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        });
        matches!(
            first.as_deref(),
            Some("windows" | "program files" | "program files (x86)" | "programdata")
        )
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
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

    #[test]
    fn reserved_names_fold_case() {
        for path in [
            ".phux-share",
            ".PHUX-SHARE",
            "notes/.phux-share",
            ".phux-tmp-1",
            "dir/.PHUX-TMP-9",
            "a/.phux-share.",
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
        assert!(!grant.contains(&SharePath::parse("A/b").unwrap()));
        assert!(!grant.contains(&SharePath::parse("A/B/c").unwrap()));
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
        assert!(validate_share_root(Path::new("/home"), Some(home)).is_err());
        assert!(validate_share_root(Path::new("/Users"), Some(home)).is_err());
        assert!(validate_share_root(Path::new("/home/example/shares/notes"), Some(home)).is_ok());
        for root in ["/home", "/HOME", "/Users", "/users", "/USERS"] {
            let error = validate_share_root(Path::new(root), None).unwrap_err();
            assert_eq!(error.reason(), "is /home or /Users", "{root}");
        }
        assert!(validate_share_root(Path::new("/Users/example/shares/notes"), None).is_ok());
        assert!(validate_share_root(Path::new("/home/example/shares/notes"), None).is_ok());
    }

    #[test]
    fn excluded_names_fold_like_dotgit() {
        for name in [
            ".ENV",
            ".env.",
            ".env ",
            "NODE_MODULES",
            "node_modules.",
            ".Venv.",
            ".VENV",
            "Target",
            "TARGET ",
            "n\u{200c}ode_modules",
            ".e\u{200c}nv",
            "t\u{feff}arget",
            ".v\u{206f}env",
            ".GIT",
        ] {
            assert!(
                is_excluded_name(name, DEFAULT_EXCLUDES),
                "{name:?} key {}",
                component_key(name)
            );
        }
        for name in [
            ".env.local",
            "targets",
            "node_modules_bak",
            "venv",
            ".github",
        ] {
            assert!(!is_excluded_name(name, DEFAULT_EXCLUDES), "{name:?}");
        }
        let notes = SharePath::parse("notes/today").unwrap();
        assert!(!path_is_excluded(&notes, DEFAULT_EXCLUDES));
        let nested = SharePath::parse("src/NODE_MODULES/index.js").unwrap();
        assert!(path_is_excluded(&nested, DEFAULT_EXCLUDES));
        assert!(SharePath::parse(".env").is_ok());
        assert!(is_temp_component(".PHUX-TMP-3-1"));
        assert!(is_temp_component(".phux-\u{200c}tmp-3-1"));
        assert!(is_store_component(".PHUX-SHARE."));
        assert!(!is_store_component(".env"));
    }

    #[test]
    fn system_directories_and_their_children_are_refused() {
        for path in [
            "/etc",
            "/etc/passwd",
            "/usr",
            "/usr/bin",
            "/bin",
            "/sbin",
            "/var",
            "/var/log",
            "/System",
            "/Library",
            "/private",
            "/private/etc",
            "/proc",
            "/sys",
            "/dev",
            "/boot",
            "/tmp/../etc",
            "/etc/../etc",
        ] {
            assert!(
                validate_share_root(Path::new(path), None).is_err(),
                "{path}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_into_a_system_directory_is_refused() {
        let dir = std::env::temp_dir().join(format!("phux-share-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/etc", dir.join("link")).unwrap();
        assert!(validate_share_root(&dir.join("link"), None).is_err());
        assert!(validate_share_root(&dir.join("link").join("passwd"), None).is_err());
        assert!(validate_share_root(&dir, None).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Grant-prefix checks that arrived with the share-grant slice. The
/// assertions are the ones that slice shipped.
#[cfg(test)]
mod grant_prefix {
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
}
