//! Real remote colour input reaches that host's CLI request, not the terminal.
use super::*;
use crate::test_support::{self, drive};
use phux_protocol::wire::frame::FrameKind;
use std::os::unix::fs::PermissionsExt;

const REMOTE: &str = "colour-touch-test — remote studio";

fn edge_press(rt: &mut rune::Runtime<Desk>, key: &str, finish: rune::TouchPhase, at: f64) {
    drive::reveal(rt, key);
    let e = crate::ui::element(rt, key);
    assert_eq!(e.rect, e.visible);
    let [x, y, w, h] = e.rect;
    let (x, y) = (x + w - 2.0, y + h / 2.0);
    rt.touch(7, rune::TouchPhase::Started, x, y, at);
    drive::settle_ticks(rt);
    rt.touch(7, finish, x, y, at + 0.05);
    drive::settle_animations(rt);
}

#[test]
fn remote_colour_touch_routes_only_to_that_host() {
    let dir = tempfile::tempdir().unwrap();
    let phux = dir.path().join("phux");
    let args = dir.path().join("phux.args");
    std::fs::write(&phux, "#!/bin/sh\nprintf '%s\\000' \"$@\" >> \"$0.args\"\n").unwrap();
    std::fs::set_permissions(&phux, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (client, mut rt) = test_support::input_fixture();
    rt.set_viewport((393.0, 852.0), 2.0);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| {
        d.phone = Some(crate::desk::phone::Phone::default());
        d.phone.as_mut().unwrap().keyboard = false;
        d.machines.phux = Some(phux.clone());
        d.machines.open = true;
        d.machines.picking = None;
        d.machines.field.replace_text("draft@computer");
        d.machines.hosts.push(Host {
            name: REMOTE.into(),
            ssh: Some("user@studio".into()),
            ssh_only: false,
            paused: false,
        });
    });
    drive::settle_animations(&mut rt);
    let field = rt.state.machines.field.clone();
    let current = rt.state.machines.current.clone();
    let hosts = rt.state.machines.hosts.clone();
    let layout = rt.state.connection.layout.clone();
    let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let _ = client.take_outbound();
    let unchanged = |rt: &rune::Runtime<Desk>| {
        assert!(rt.state.machines.open);
        assert_eq!(rt.state.machines.field, field);
        assert_eq!(rt.state.machines.current, current);
        assert_eq!(rt.state.machines.hosts, hosts);
        assert_eq!(rt.state.connection.layout, layout);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert!(std::sync::Arc::ptr_eq(
            rt.state.connection.client.as_ref().unwrap(),
            &client
        ));
        assert!(!rt.state.phone.as_ref().unwrap().keyboard);
        for frame in test_support::sent(&client) {
            assert!(
                !matches!(
                    frame,
                    FrameKind::InputKey { .. }
                        | FrameKind::InputPaste { .. }
                        | FrameKind::InputMouse { .. }
                        | FrameKind::Command { .. }
                ),
                "colour control leaked session input: {frame:?}"
            );
        }
    };
    let button = format!("machine-color-{REMOTE}");
    drive::reveal(&mut rt, &button);
    drive::tap(&mut rt, &button, 1.0);
    drive::settle_animations(&mut rt);
    assert_eq!(rt.state.machines.picking.as_deref(), Some(REMOTE));
    unchanged(&rt);
    let swatch = format!("machine-swatch-{REMOTE}-blue");
    edge_press(&mut rt, &swatch, rune::TouchPhase::Cancelled, 2.0);
    assert_eq!(rt.state.machines.picking.as_deref(), Some(REMOTE));
    assert!(!args.exists());
    unchanged(&rt);
    edge_press(&mut rt, &swatch, rune::TouchPhase::Ended, 3.0);
    assert!(rt.state.machines.picking.is_none());
    // Await the worker, not a guessed sleep or a process-global colour table.
    // Do not pump Recolored: that would start registry/discovery refreshes.
    let done = rt
        .state
        .machines
        .done
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("recolour worker completed");
    assert!(matches!(done, Done::Recolored(ref name, Ok(())) if name == REMOTE));
    assert_eq!(
        std::fs::read(&args).unwrap(),
        format!("host\0color\0{REMOTE}\0blue\0").as_bytes()
    );
    unchanged(&rt);
}
