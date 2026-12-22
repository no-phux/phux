use phux_core::project_identity::attr;
use phux_protocol::ids::SessionId;

use super::*;

fn session(id: u32, name: &str, attrs: &[(&str, &str)]) -> SessionInfo {
    let pairs = attrs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()));
    SessionInfo::new(SessionId::new(id), name.to_owned()).with_attrs(pairs.collect())
}

#[test]
fn a_worktree_owns_the_sessions_made_in_it_and_no_namesake() {
    let sessions = [
        session(1, "example", &[(attr::CHECKOUT, "/b/example")]),
        session(2, "renamed", &[(attr::CHECKOUT, "/a/example")]),
        session(3, "recipe", &[("directory", "/c/example")]),
    ];
    let found = |path: &str| {
        let binding = bindings(&sessions, Path::new(path));
        let session = binding.session("example").map(str::to_owned);
        (session, binding.namesake.map(|s| s.name.clone()))
    };
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(found("/a/example"), (name("renamed"), name("example")));
    assert_eq!(found("/b/example"), (name("example"), None));
    assert_eq!(found("/c/example"), (name("recipe"), name("example")));
    assert_eq!(found("/d/example"), (None, name("example")));
}

/// A session that recorded nothing is not taken for the worktree's own.
#[test]
fn a_session_with_no_recorded_checkout_is_only_a_namesake() {
    let sessions = [session(1, "example", &[])];
    let binding = bindings(&sessions, Path::new("/a/example"));
    assert!(binding.here.is_empty());
    let namesake = binding.namesake.map(made_in);
    assert_eq!(namesake.as_deref(), Some("recorded no checkout"));
}

/// One recorded elsewhere may still be this worktree's only when that place is
/// gone and it was a checkout of the same repository.
#[test]
fn a_namesake_may_be_from_here_only_if_nothing_shows_otherwise() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
    let git = dir.path().join(".git");
    std::fs::create_dir(&git).map_err(|err| err.to_string())?;
    let config = "[remote \"origin\"]\nurl = git@github.com:team/work.git\n";
    std::fs::write(git.join("config"), config).map_err(|err| err.to_string())?;
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").map_err(|err| err.to_string())?;
    let ours = "github.com/team/work";
    let here = |attrs: &[(&str, &str)]| may_be_from(&session(1, "example", attrs), dir.path());
    assert!(here(&[]), "it does not say");
    assert!(here(&[(attr::CHECKOUT, "/gone"), (attr::ID, ours)]));
    assert!(
        !here(&[(attr::CHECKOUT, "/"), (attr::ID, ours)]),
        "that one exists"
    );
    assert!(!here(&[
        (attr::CHECKOUT, "/gone"),
        (attr::ID, "github.com/team/other")
    ]));
    assert!(
        !here(&[(attr::CHECKOUT, "/gone")]),
        "of no known repository"
    );
    Ok(())
}
