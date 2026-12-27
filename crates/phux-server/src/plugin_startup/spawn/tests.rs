#[cfg(target_os = "linux")]
#[test]
fn pdeathsig_treats_pid_one_and_a_subreaper_as_distinct_from_init() {
    assert!(
        !super::parent_died_before_pdeathsig(1, 1),
        "a pid-1 parent is still alive when getppid is 1"
    );
    assert!(
        !super::parent_died_before_pdeathsig(42, 42),
        "the captured parent is still alive"
    );
    assert!(
        super::parent_died_before_pdeathsig(42, 1),
        "reparenting to init means the parent died"
    );
    assert!(
        super::parent_died_before_pdeathsig(42, 7),
        "a subreaper is not pid 1, and is still not the captured parent"
    );
}
