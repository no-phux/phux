//! Tab closes, held closes and server closes retire projected native views.
use super::*;

#[test]
fn retiring_a_native_view_never_closes_its_terminal() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, _| assert!(d.retire_terminals(vec![id(41)])));

    assert_eq!(shown(&rt), Some(id(41)));
    assert!(rt.state.connection.wanted.is_none());
    let frames = crate::wire_fixture::outbound(&client);
    assert!(
        frames.is_empty(),
        "nothing is sent for a native view: {frames:?}"
    );
}
