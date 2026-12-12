//! A `SPAWN_RESOURCE` without `initial_size` starts at the size of the
//! session's view in use.

use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::{AttachTarget, FrameKind, ViewportInfo};
use phux_server_testkit::{Spawn, ascii_key, send_frame};

use crate::common::{Server, attach_create, attach_frame, find, spawned, state};

/// A headless spawn (`phux spawn`) into a session two views show starts at
/// the size of the view used last, whichever attached first or is smaller,
/// rather than the 80x24 default no client asked for.
#[test]
fn a_headless_spawn_takes_the_size_of_the_view_in_use() {
    phux_server_testkit::run_local(async {
        let server = Server::start(None, |_| {});
        let mut desk = server.connect().await;
        let owner = attach_create(&mut desk, "default", None, None)
            .await
            .focused_resource;
        let viewport = ViewportInfo::new(120, 40);
        send_frame(&mut desk, &FrameKind::ViewportResize { viewport }).await;
        let mut phone = server.connect().await;
        let attach = FrameKind::Attach {
            attach_id: 1,
            target: AttachTarget::ByName("default".to_owned()),
            viewport: ViewportInfo::new(60, 20),
            request_scrollback: false,
            scrollback_limit_lines: 0,
            role_policy: None,
        };
        attach_frame(&mut phone, &attach).await;
        let mut headless = server.connect().await;
        for (request_id, user, expected) in [(30, &mut desk, (120, 40)), (40, &mut phone, (60, 20))]
        {
            let key = phux_server_testkit::input_key(owner.clone(), ascii_key('a', PhysicalKey::A));
            send_frame(user, &key).await;
            state(user, request_id).await;
            let spawn = Spawn {
                owner_terminal: Some(owner.clone()),
                ..Spawn::command(&["/bin/cat"])
            };
            let pane = spawned(&mut headless, request_id + 1, spawn).await;
            let snapshot = state(&mut headless, request_id + 2).await;
            let info = find(&snapshot, &pane).unwrap();
            assert_eq!((info.cols, info.rows), expected, "the view typed in last");
        }

        drop((desk, phone, headless));
        server.stop().await;
    });
}
