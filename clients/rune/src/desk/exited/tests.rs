use super::*;

#[test]
fn the_line_names_the_ending_and_the_time_when_known() {
    let line = |outcome, ran| Exited { outcome, ran }.line();
    let ran = Some(Duration::from_millis(4_240));
    assert_eq!(line(Some(Outcome::Exited(3)), ran), "exited 3 · 4.2 s");
    assert_eq!(line(Some(Outcome::Signaled(9)), None), "killed by signal 9");
    assert_eq!(line(None, None), "exited");
}

#[test]
fn only_a_start_this_window_saw_is_timed() {
    let (old, new) = (ResourceId::local(1), ResourceId::local(2));
    let mut lifetimes = Lifetimes::default();
    lifetimes.listed(std::iter::once(&old), true);
    lifetimes.listed([&old, &new].into_iter(), false);
    lifetimes.exited(&old);
    lifetimes.exited(&new);
    assert!(
        !lifetimes.ran.contains_key(&old),
        "running before the window looked"
    );
    assert!(lifetimes.ran.contains_key(&new));
    lifetimes.listed(std::iter::once(&old), false);
    assert!(lifetimes.ran.is_empty(), "a closed pane is forgotten");
}
