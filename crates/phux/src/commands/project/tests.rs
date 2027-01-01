use super::*;

type Tested = Result<(), Box<dyn std::error::Error>>;

#[test]
fn worktrees_of_one_repository_share_an_identity() -> Tested {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo)?;
    let git = |args: &[&str], cwd: &Path| -> Tested {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()?;
        assert!(status.success(), "git {args:?}");
        Ok(())
    };
    git(&["init", "-q"], &repo)?;
    git(&["commit", "-q", "--allow-empty", "-m", "x"], &repo)?;
    git(&["worktree", "add", "-q", "../wt"], &repo)?;
    std::fs::create_dir(repo.join("sub"))?;

    let main = resolve_path(&repo.join("sub"))?;
    let linked = resolve_path(&dir.path().join("wt"))?;
    assert_eq!(main.root, repo.canonicalize()?);
    assert_eq!(main.identity, linked.identity);
    assert_ne!(main.root, linked.root);
    assert_eq!(main.trust_key(), linked.trust_key());
    assert_eq!(main.trust_key().recipe, Path::new(RECIPE_PATH));
    assert_eq!(linked.session(), "wt");
    assert_eq!(main.label(), "repo");
    assert_eq!(linked.label(), "repo");

    let plain = resolve_path(dir.path())?;
    assert_eq!(plain.identity, plain.root);
    Ok(())
}

#[test]
fn catalog_paths_expand_home_and_refuse_relative() -> Tested {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home.filter(|home| !home.as_os_str().is_empty()) {
        assert_eq!(expand_home(Path::new("~/code"))?, home.join("code"));
    }
    assert_eq!(expand_home(Path::new("/abs"))?, PathBuf::from("/abs"));
    assert!(expand_home(Path::new("rel/path")).is_err());
    Ok(())
}

/// A comment in a repository can't hide the command that is approved.
#[test]
fn what_is_approved_is_shown_as_it_is() {
    let recipe = "# \u{9b}2K\u{202e} fine\n[[tabs]]\n\tname = \"é\"\n";
    assert_eq!(
        for_review(recipe),
        "    # \\u{9b}2K\\u{202e} fine\n    [[tabs]]\n    \tname = \"é\"\n"
    );
}
