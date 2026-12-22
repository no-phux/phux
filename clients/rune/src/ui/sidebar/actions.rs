//! Session actions in a stable slot, separate from the header's select/drag hit.

use super::super::{CloseAt, Tokens, close_button, icons, row_action};
use crate::desk::Desk;
use phux_protocol::ids::SessionKey;
use rune::{Color, Cursor, El, el};

/// The row owns hover. Each target still gives feedback on press.
pub(super) fn header_target(target: El, t: &Tokens) -> El {
    t.kit
        .interactive_with(target, Color::TRANSPARENT, t.kit.c.pressed)
}

/// A session's fold: its own press, since the heading's opens the session.
pub(super) fn fold_button(path: &str, name: &str, folded: bool, t: &Tokens) -> El {
    let path = path.to_owned();
    let help = super::Heading::Session.fold_help(folded);
    header_target(el().key(super::element_keys::fold(&path)), t)
        .cursor(Cursor::Pointer)
        .size(t.space.pointer_min + t.space.s1, t.space.row_h)
        .radius(t.radius.sm)
        .center()
        .focusable(false)
        .role("button")
        .expanded(!folded)
        .label(format!("{help} {name}"))
        .help(help)
        .on_press(move |d: &mut Desk| d.toggle_fold(&path, folded))
        .child(super::outline::chevron(folded, t))
}

/// A fixed close slot for local sessions. Satellites have no supported
/// session mutation on this connection, so expose no misleading button.
pub(super) fn session_controls(key: Option<SessionKey>, name: &str, t: &Tokens) -> El {
    let Some(key) = key else { return el() };
    // Its own press handler owns the hit, including pointer moves: Rune
    // does not forward a child button's gesture to its draggable parent.
    // Pointer only: the list's arrows press what they reach, so a Tab stop
    // here would ask to end the session as focus passed. The palette and
    // the session's right-click menu close it too.
    close_button(
        super::element_keys::session_close(key),
        format!("Close session {name}"),
        CloseAt::Row,
        t,
        move |d: &mut Desk| d.close_session_key(key),
    )
}

/// A new terminal in this session, without selecting it first: the
/// header's ⊕. Satellites take no session mutation on this connection.
pub(super) fn new_terminal(key: Option<SessionKey>, name: &str, t: &Tokens) -> El {
    let Some(key) = key else { return el() };
    row_action(
        &icons::PLUS,
        super::element_keys::session_new_terminal(key),
        format!("New pane in {name}"),
        t,
        move |d: &mut Desk| d.new_terminal_in_session(key),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{Desk, Pending};
    use phux_client_runtime::control::Topology;
    use phux_protocol::ids::{ResourceId, SessionId, WindowId};
    use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
    use rune::{Cx, Env, row};

    fn key() -> SessionKey {
        SessionKey::new([2; 16]).unwrap()
    }

    fn header(_: &Desk, _: &mut Cx<Desk>) -> El {
        let ink = crate::ui::tokens_for(true, None);
        let t: &Tokens = ink.as_ref();
        let header = row()
            .size(t.space.sidebar_w, t.space.row_h)
            .items_center()
            .on_press(|d: &mut Desk| d.show_session("empty"))
            .on_double_press(|d: &mut Desk| d.rename_session(key(), "empty"))
            .child(session_controls(Some(key()), "cached label", t));
        super::super::drag::reorderable(header, Some(key()), false, t)
    }

    #[test]
    fn a_close_button_owns_its_press_in_a_selectable_draggable_header() {
        let (client, _) = crate::test_support::input_fixture();
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(client.clone());
        let snapshot =
            SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
                .with_sessions(vec![
                    SessionInfo::new(SessionId::new(1), "budget"),
                    SessionInfo::new(SessionId::new(2), "empty"),
                ]);
        let request_id = client
            .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
            .unwrap();
        client
            .feed(phux_protocol::wire::frame::FrameKind::CommandResult {
                request_id,
                result: phux_protocol::wire::frame::CommandResult::OkWith(
                    phux_protocol::wire::frame::CommandValue::State(snapshot.clone()),
                ),
            })
            .unwrap();
        desk.connection.topology = Some(Topology::from_snapshot(&snapshot));
        desk.connection.topology.as_mut().unwrap().sessions[1].key = Some(key());
        let mut rt = crate::test_support::runtime(desk, header, (240.0, 80.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let button = crate::ui::element_keys::session_close(key());
        let (x, y) = rt.find(&button).expect("an always-visible close control");
        let rect = rt.presented(&button).unwrap().0;
        let side = phux_design::tokens::SPACE.pointer_min;
        assert_eq!((rect[2], rect[3]), (side, side), "a pointer target");
        let _ = client.take_outbound();

        rt.pointer_down(x, y);
        rt.pointer_move(x + 6.0, y + 6.0);
        rt.frame(0.0);
        assert!(
            rt.state.connection.reorder.held.is_none(),
            "the parent never starts dragging"
        );
        assert_eq!(client.selected_session(), Some(1));
        rt.pointer_up(x + 6.0, y + 6.0);
        rt.frame(0.0);
        rt.update(|d, _| d.cancel_pending());

        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(
            rt.state.pending,
            Some(Pending::CloseSession(key(), "empty".into())),
            "the question uses topology, not a stale rendered name",
        );
        assert_eq!(
            client.selected_session(),
            Some(1),
            "the header never selects"
        );
        assert!(
            rt.state.connection.tabs.renaming.is_none(),
            "the header never double-presses"
        );
        rt.update(|d, _| d.cancel_pending());
        assert!(
            client.take_outbound().is_empty(),
            "press and cancel send no commands"
        );

        assert!(rt.accessibility_action(&button, rune::a11y::Action::Click, None));
        rt.frame(0.0);
        assert_eq!(
            rt.state.pending,
            Some(Pending::CloseSession(key(), "empty".into()))
        );
    }

    #[test]
    fn a_merged_row_action_owns_its_press_without_selecting_or_dragging() {
        let (client, _) = crate::test_support::input_fixture();
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(client.clone());
        desk.settings_open = false;
        desk.settings.session_actions = Some(false);
        let session = crate::test_support::server::session(1, "work", 2);
        let pane = crate::test_support::server::pane(
            1,
            &session,
            "Review deployment logs",
            Some("~/workspace/api"),
        );
        let mut topology = crate::desk::topology(vec![session], vec![pane]);
        crate::test_support::server::terminal_resources(&mut topology);
        desk.connection.topology = Some(topology);
        let mut rt = crate::test_support::runtime(
            desk,
            crate::ui::view,
            (1100.0, 720.0),
            Env::new(true, 1.0),
        );
        rt.update(|d, _| d.views.spec.merge_single = true);
        for t in [0.0, 1.0] {
            rt.frame(t);
        }
        let close = crate::ui::element_keys::session_close(key());
        let row = crate::ui::element_keys::sidebar_row(&ResourceId::local(1));
        let (rx, ry) = rt.find(&row).unwrap();
        rt.pointer_move(rx, ry);
        crate::test_support::drive::settle(&mut rt);
        assert!(rt.presented(&close).unwrap().1 > 0.99, "revealed on hover");
        let (x, y) = rt.find(&close).unwrap();
        let layout = rt.state.connection.layout.clone();
        rt.pointer_down(x, y);
        rt.pointer_move(x + 80.0, y + 80.0);
        rt.frame(0.0);
        assert!(
            rt.state.connection.reorder.held.is_none(),
            "the row never starts dragging"
        );
        rt.pointer_up(x + 80.0, y + 80.0);
        rt.frame(0.0);
        assert!(rt.state.pending.is_none(), "a cancelled press does nothing");
        rt.pointer_move(x, y);
        crate::test_support::drive::settle(&mut rt);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(
            rt.state.pending,
            Some(Pending::CloseSession(key(), "work".into())),
            "the nested close owns its press"
        );
        assert!(
            rt.state.connection.wanted.is_none(),
            "the row and its session heading did not also press"
        );
        assert_eq!(rt.state.connection.layout, layout);
        assert!(rt.state.connection.tabs.renaming.is_none());
        rt.update(|d, _| d.cancel_pending());
        let _ = client.take_outbound();
    }

    #[test]
    fn a_satellite_exposes_no_close_button() {
        fn satellite(_: &Desk, _: &mut Cx<Desk>) -> El {
            let ink = crate::ui::tokens_for(true, None);
            session_controls(None, "satellite", ink.as_ref())
        }
        let desk = crate::test_support::window();
        let mut rt =
            crate::test_support::runtime(desk, satellite, (80.0, 30.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(!rt.accessibility_action(
            &crate::ui::element_keys::session_close(key()),
            rune::a11y::Action::Click,
            None,
        ));
        rt.pointer_down(10.0, 10.0);
        rt.pointer_up(10.0, 10.0);
        rt.frame(0.0);
        assert!(rt.state.pending.is_none());
    }
}
