//! A view's size lock (`phux.view.size-lock/v1`) against other viewers.

use super::*;
use crate::runtime::commands::terminal::terminal_input::handle_size_lock;

fn drain(receiver: &mut StubRx) -> Option<(u16, u16)> {
    let mut last = None;
    while let Ok(request) = receiver.resize.try_recv() {
        last = Some((request.cols, request.rows));
    }
    last
}

/// A desktop sizing its panes explicitly locks them: the phone's viewport,
/// use and explicit resizes leave them alone; unlocking restores `active`.
#[test]
fn a_locked_view_keeps_its_explicit_sizes_until_it_unlocks() {
    use phux_config::WindowSize;
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let mut receiver = register_stub(&state, pane);
    state.with_mut(|s| s.config_mut().window_size = WindowSize::Active);
    let desk = attach_client(&state, "home");
    let phone = attach_client(&state, "home");
    let wire = state.with_mut(|s| s.idspace.intern_resource(pane));
    let dims = || state.with(|s| s.registry().terminal(pane).map(|t| t.dims));

    handle_terminal_resize(&state, desk, &wire, (150, 40), None);
    handle_viewport_resize(&state, phone, &ViewportInfo::new(44, 30));
    assert_eq!(dims(), Some((44, 30)), "unlocked, the phone takes the pane");
    drain(&mut receiver);

    handle_size_lock(&state, desk, b"true");
    assert_eq!(
        drain(&mut receiver),
        Some((150, 40)),
        "the claim puts it back"
    );
    assert_eq!(state.with(|s| s.terminal_size_owner(pane)), Some(desk));

    handle_viewport_resize(&state, phone, &ViewportInfo::new(40, 28));
    state.with_mut(|s| note_client_activity(s, phone));
    handle_terminal_resize(&state, phone, &wire, (40, 28), None);
    assert_eq!(drain(&mut receiver), None, "the phone resizes nothing");
    assert_eq!(dims(), Some((150, 40)));
    handle_terminal_resize(&state, desk, &wire, (160, 44), None);
    assert_eq!(
        drain(&mut receiver),
        Some((160, 44)),
        "the holder still can"
    );

    handle_size_lock(&state, desk, b"bogus");
    state.with_mut(|s| note_client_activity(s, phone));
    assert_eq!(
        drain(&mut receiver),
        None,
        "a malformed write changes nothing"
    );

    handle_size_lock(&state, desk, b"false");
    state.with_mut(|s| note_client_activity(s, phone));
    assert_eq!(
        drain(&mut receiver),
        Some((40, 28)),
        "unlocked: active again"
    );
}

/// A viewport-voting view's lock holds its viewport over `smallest`, and
/// the lock ends with the attachment.
#[test]
fn a_locked_viewport_wins_until_its_view_leaves() {
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let mut receiver = register_stub(&state, pane);
    let desk = attach_client(&state, "home");
    let phone = attach_client(&state, "home");
    handle_viewport_resize(&state, desk, &ViewportInfo::new(160, 48));
    handle_viewport_resize(&state, phone, &ViewportInfo::new(44, 30));
    assert_eq!(drain(&mut receiver), Some((44, 30)), "smallest");

    handle_size_lock(&state, desk, b"true");
    assert_eq!(drain(&mut receiver), Some((160, 48)));
    handle_viewport_resize(&state, phone, &ViewportInfo::new(40, 28));
    assert_ne!(
        drain(&mut receiver),
        Some((40, 28)),
        "the phone's vote loses"
    );

    state.with_mut(|s| s.detach(desk));
    assert_eq!(drain(&mut receiver), Some((40, 28)), "the policy resumes");
}

/// Views that size their panes explicitly: when the one whose size a pane has
/// leaves, the pane goes back to the size of the view used last that has one.
/// One whose size it does not have leaves without a word, and so does the last.
#[test]
fn a_view_that_leaves_gives_back_the_size_it_set() {
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let mut receiver = register_stub(&state, pane);
    let first = attach_client(&state, "home");
    let old = attach_client(&state, "home");
    let small = attach_client(&state, "home");
    let watcher = attach_client(&state, "home");
    let wire = state.with_mut(|s| s.idspace.intern_resource(pane));
    let dims = || state.with(|s| s.registry().terminal(pane).map(|t| t.dims));

    handle_terminal_resize(&state, first, &wire, (150, 40), None);
    handle_terminal_resize(&state, old, &wire, (90, 20), None);
    handle_terminal_resize(&state, small, &wire, (60, 15), None);
    state.with_mut(|s| {
        note_client_activity(s, old);
        note_client_activity(s, first);
        note_client_activity(s, watcher);
    });
    drain(&mut receiver);

    state.with_mut(|s| s.forget_connection(small));
    assert_eq!(drain(&mut receiver), Some((150, 40)), "the one used last");
    assert_eq!(dims(), Some((150, 40)));
    state.with_mut(|s| s.forget_connection(old));
    assert_eq!(drain(&mut receiver), None, "the pane had another's size");
    state.with_mut(|s| s.forget_connection(first));
    assert_eq!(drain(&mut receiver), None, "nobody left asked for a size");
    assert_eq!(dims(), Some((150, 40)));
}

/// A size lock of another view stands when the view that sized the pane
/// before the claim leaves.
#[test]
fn a_view_that_leaves_does_not_move_a_locked_pane() {
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let mut receiver = register_stub(&state, pane);
    let first = attach_client(&state, "home");
    let second = attach_client(&state, "home");
    let holder = attach_client(&state, "home");
    let wire = state.with_mut(|s| s.idspace.intern_resource(pane));

    handle_terminal_resize(&state, first, &wire, (150, 40), None);
    handle_terminal_resize(&state, second, &wire, (60, 15), None);
    handle_size_lock(&state, holder, b"true");
    drain(&mut receiver);

    state.with_mut(|s| s.forget_connection(second));
    assert_eq!(drain(&mut receiver), None, "the holder decides");
}

/// `phux.sized-by/v1` names the view whose size the pane has: the smaller
/// phone's viewport under `smallest`, then the desktop's explicit resize,
/// the phone again once the desktop leaves, and nobody once both have.
#[test]
fn the_sized_by_record_names_the_view_whose_size_won() {
    let key = phux_protocol::wire::frame::RESOURCE_SIZED_BY_KEY;
    let state = SharedState::new();
    let (_, pane) = state.with_mut(|s| s.seed_session("home"));
    let _receiver = register_stub(&state, pane);
    let desk = attach_client(&state, "home");
    let phone = attach_client(&state, "home");
    let wire = state.with_mut(|s| {
        s.set_client_name(phone, "phux-rune/1.0".to_owned());
        s.set_client_platform(phone, phux_protocol::caps::ClientPlatform::parse("ios"));
        s.idspace.intern_resource(pane)
    });
    let scope = phux_protocol::wire::frame::Scope::Resource(wire.clone());
    let record = || {
        state
            .with(|s| s.metadata().get(&scope, key))
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    };
    let wire_id = |client: ClientId| crate::runtime::wire_client(client).get();
    let sizer = || record().map(|record| record["client"].clone());
    let id = |client: ClientId| Some(wire_id(client).into());

    handle_viewport_resize(&state, desk, &ViewportInfo::new(160, 48));
    assert_eq!(sizer(), id(desk), "the desk sized it");
    handle_viewport_resize(&state, phone, &ViewportInfo::new(44, 30));
    assert_eq!(
        record(),
        Some(serde_json::json!({
            "client": wire_id(phone), "client_name": "phux-rune/1.0", "platform": "ios",
        })),
        "smallest: the phone's size won"
    );
    handle_viewport_resize(&state, desk, &ViewportInfo::new(150, 40));
    assert_eq!(sizer(), id(phone), "the desk's vote still loses");

    handle_terminal_resize(&state, desk, &wire, (120, 40), None);
    assert_eq!(sizer(), id(desk), "the desk took it");
    state.with_mut(|s| s.forget_connection(desk));
    assert_eq!(
        sizer(),
        id(phone),
        "the desk left; the phone sizes it again"
    );
    state.with_mut(|s| s.forget_connection(phone));
    assert_eq!(record(), None, "no sizer is left");
}
