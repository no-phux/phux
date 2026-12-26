//! Which branch a folder is on, read from Git's own files: no `git` runs.

use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Length of the short hash shown for a detached `HEAD`.
const SHORT_HASH_LEN: usize = 8;
/// A path at its longest, and its `gitdir:`.
const MOST_READ: u64 = 4096 + 16;

/// The `HEAD` file of the checkout `cwd` is in, and the branch it names or the
/// short hash it is detached at. `None` outside a repository.
#[must_use]
pub fn head(cwd: &Path) -> Option<(PathBuf, String)> {
    let head = head_file_for(cwd)?;
    let contents = start_of(&head)?;
    let branch = parse_head(&contents)?;
    Some((head, branch))
}

/// Walk up from `cwd` to the first ancestor holding a `.git` entry and
/// resolve it to that repository's `HEAD` file. Handles both the plain
/// `.git/` directory and the worktree `.git` *file* (`gitdir: <path>`).
fn head_file_for(cwd: &Path) -> Option<PathBuf> {
    for dir in cwd.ancestors() {
        let dot_git = dir.join(".git");
        let Ok(meta) = std::fs::symlink_metadata(&dot_git) else {
            continue;
        };
        let git_dir = if meta.is_dir() {
            dot_git
        } else {
            // Worktree gitfile: a one-line `gitdir: <path>` pointer to the
            // per-worktree dir (which holds its own HEAD). A relative
            // pointer is resolved against the directory holding `.git`.
            let contents = start_of(&dot_git)?;
            let pointer = contents.strip_prefix("gitdir:")?.trim();
            if pointer.is_empty() {
                return None;
            }
            let target = PathBuf::from(pointer);
            if target.is_absolute() {
                target
            } else {
                dir.join(target)
            }
        };
        let head = git_dir.join("HEAD");
        return head.is_file().then_some(head);
    }
    None
}

/// A pointer file is one short line. Anyone may have written this one, so no
/// more is read, and nothing that is not a plain file.
fn start_of(file: &Path) -> Option<String> {
    if !file.is_file() {
        return None;
    }
    let mut text = String::new();
    let file = std::fs::File::open(file).ok()?;
    file.take(MOST_READ).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Parse the first line of a `HEAD` file into a display label:
/// `ref: refs/heads/<branch>` yields `<branch>` (slashes in the branch
/// name preserved); any other ref yields its last path component; a
/// detached commit hash yields its first [`SHORT_HASH_LEN`] characters.
fn parse_head(contents: &str) -> Option<String> {
    let line = contents.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    if let Some(reference) = line.strip_prefix("ref:") {
        let reference = reference.trim();
        let branch = reference
            .strip_prefix("refs/heads/")
            .unwrap_or_else(|| reference.rsplit('/').next().unwrap_or(reference));
        return (!branch.is_empty()).then(|| branch.to_owned());
    }
    // Detached HEAD: a bare object hash. Anything that isn't hex is a
    // malformed HEAD we refuse to label rather than mislabel.
    if line.len() >= SHORT_HASH_LEN && line.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(line[..SHORT_HASH_LEN].to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(cwd: &Path) -> Option<String> {
        head(cwd).map(|(_, branch)| branch)
    }

    /// Build a fixture repo dir with `.git/HEAD` holding `head_contents`.
    fn fixture_repo(head_contents: &str) -> std::io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let git = dir.path().join(".git");
        std::fs::create_dir(&git)?;
        std::fs::write(git.join("HEAD"), head_contents)?;
        Ok(dir)
    }

    #[test]
    fn head_contents_map_to_labels() -> std::io::Result<()> {
        for (head, label) in [
            ("ref: refs/heads/main\n", Some("main")),
            (
                "ref: refs/heads/wave2/herdr-sidebar\n",
                Some("wave2/herdr-sidebar"),
            ),
            (
                "6eaca20deadbeef00112233445566778899aabb\n",
                Some("6eaca20d"),
            ),
            ("not a ref and not a hash\n", None),
        ] {
            let repo = fixture_repo(head)?;
            assert_eq!(branch(repo.path()).as_deref(), label, "{head:?}");
        }
        Ok(())
    }

    #[test]
    fn subdirectory_resolves_to_the_enclosing_repo() -> std::io::Result<()> {
        let repo = fixture_repo("ref: refs/heads/feature\n")?;
        let nested = repo.path().join("src").join("deep");
        std::fs::create_dir_all(&nested)?;
        assert_eq!(branch(&nested), Some("feature".to_owned()));
        Ok(())
    }

    #[test]
    fn non_repo_directory_yields_none() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(branch(dir.path()), None);
        Ok(())
    }

    #[test]
    fn worktree_gitfile_resolves_to_the_pointed_head() -> std::io::Result<()> {
        // Layout: `main/.git/worktrees/wt` holds the worktree HEAD;
        // `wt/.git` is a file pointing at it (absolute pointer, the form
        // `git worktree add` writes).
        let root = tempfile::tempdir()?;
        let wt_git_dir = root.path().join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&wt_git_dir)?;
        std::fs::write(wt_git_dir.join("HEAD"), "ref: refs/heads/wt-branch\n")?;
        let wt = root.path().join("wt");
        std::fs::create_dir(&wt)?;
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", wt_git_dir.display()),
        )?;
        assert_eq!(branch(&wt), Some("wt-branch".to_owned()));
        Ok(())
    }

    #[test]
    fn relative_gitfile_pointer_resolves_against_the_worktree() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let wt = root.path().join("wt");
        let gitdir = wt.join("gitstate");
        std::fs::create_dir_all(&gitdir)?;
        std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/rel\n")?;
        std::fs::write(wt.join(".git"), "gitdir: gitstate\n")?;
        assert_eq!(branch(&wt), Some("rel".to_owned()));
        Ok(())
    }

    #[test]
    fn parse_head_rejects_empty_and_short_input() {
        assert_eq!(parse_head(""), None);
        assert_eq!(parse_head("\n"), None);
        assert_eq!(parse_head("abc"), None); // too short for a hash
        assert_eq!(parse_head("ref: refs/heads/"), None);
    }
}
