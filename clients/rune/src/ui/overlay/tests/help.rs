//! The real Find toolbar's pointer and keyboard tooltip contracts.
use super::*;

fn toolbar() -> Runtime<Desk> {
    let mut rt = window(true, None, false);
    rt.update(|d, _| {
        d.open_find();
        d.connection.find_query.replace_text("test");
        d.run_search();
    });
    settle(&mut rt);
    rt.pointer_move(0.0, 0.0);
    rt.frame(1.0 / 60.0);
    rt
}

#[test]
fn a_confirmation_over_find_swallows_keys_that_do_not_answer_it() {
    let mut rt = toolbar();
    assert!(
        rt.state.connection.find_query.focused,
        "Find holds the keyboard"
    );
    let before = rt.state.connection.find_query.text.clone();
    rt.update(|d, _| {
        d.pending = Some(crate::desk::Pending::Close(
            phux_protocol::ids::ResourceId::local(1),
        ));
    });
    settle(&mut rt);
    let _ = rt.state.connection.client.as_ref().unwrap().take_outbound();
    rt.key(crate::keys::plain(Key::Text("x".into())));
    settle(&mut rt);
    assert_eq!(
        rt.state.connection.find_query.text, before,
        "the query is not edited"
    );
    assert!(rt.state.pending.is_some(), "x does not answer the bar");
    crate::test_support::no_terminal_input(&rt.state);
    rt.key(crate::keys::plain(Key::Escape));
    settle(&mut rt);
    assert_eq!(rt.state.pending, None, "Escape still answers it");
    crate::test_support::no_terminal_input(&rt.state);
}
