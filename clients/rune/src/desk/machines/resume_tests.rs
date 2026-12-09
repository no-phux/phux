//! A paused machine is never listed; resumed, it is listed at once, not
//! at the next relisting half a minute on.

use super::*;

#[test]
fn a_resumed_machine_is_listed_as_soon_as_it_resumes() {
    let host = |paused| Host {
        name: "mini".to_owned(),
        ssh: None,
        ssh_only: false,
        paused,
    };
    let private = tempfile::tempdir().unwrap();
    // A private missing executable can never reach an installed CLI.
    let mut machines = Machines::new(None, Some(private.path().join("not-a-cli")));
    let wanted: HashSet<_> = [Some("mini".to_owned())].into();
    machines.hosts = vec![host(true)];
    machines.want(wanted.clone(), 0.0);
    assert!(machines.peeking.is_empty(), "paused: never listed");
    machines.hosts = vec![host(false)];
    machines.want(wanted, 1.0);
    assert!(
        machines.peeking.contains(&Some("mini".to_owned())),
        "resumed: listed at once"
    );
}
