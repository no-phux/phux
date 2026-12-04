use super::*;

#[test]
fn worktrees_of_one_repository_share_an_identity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    let git = |args: &[&str], cwd: &Path| {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .expect("git");
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"], &repo);
    git(&["commit", "-q", "--allow-empty", "-m", "x"], &repo);
    git(&["worktree", "add", "-q", "../wt"], &repo);
    std::fs::create_dir(repo.join("sub")).expect("mkdir");

    let main = resolve_path(&repo.join("sub")).expect("main");
    let linked = resolve_path(&dir.path().join("wt")).expect("linked");
    assert_eq!(main.root, repo.canonicalize().expect("canonical"));
    assert_eq!(main.identity, linked.identity);
    assert_ne!(main.root, linked.root);
    assert_eq!(main.trust_key(), linked.trust_key());
    assert_eq!(main.trust_key().recipe, Path::new(RECIPE_PATH));
    assert_eq!(linked.session(), "wt");
    assert_eq!(main.label(), "repo");
    assert_eq!(linked.label(), "repo");

    let plain = resolve_path(dir.path()).expect("plain dir");
    assert_eq!(plain.identity, plain.root);
}

#[test]
fn catalog_paths_expand_home_and_refuse_relative() {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home.filter(|home| !home.as_os_str().is_empty()) {
        assert_eq!(
            expand_home(Path::new("~/code")).expect("tilde"),
            home.join("code")
        );
    }
    assert_eq!(
        expand_home(Path::new("/abs")).expect("abs"),
        PathBuf::from("/abs")
    );
    assert!(expand_home(Path::new("rel/path")).is_err());
}
