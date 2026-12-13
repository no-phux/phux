//! A find-in-all-panes landing against a real server: the match is
//! thousands of lines up.
use super::*;

#[test]
fn portable_real_find_landing_opens_copy_mode_on_a_deep_match() {
    phux_server_testkit::run_local(async {
        let (server, socket) = Server::start("find.sock").await;
        let script =
            "echo needle-old; seq 1 8000; echo needle-new; seq 1 50; echo all-done; exec cat";
        let seeded = async {
            let mut control = Connection::connect(&socket).await.ok()?;
            let launch = LaunchSpec::new(vec!["/bin/sh".into(), "-c".into(), script.into()]);
            let pane = phux_client::org::create_session(
                &mut control,
                phux_client::org::mint_operation(),
                "find".into(),
                SessionLifetime::Persistent,
                Some(Box::new(launch)),
            )
            .await
            .ok()?
            .target?
            .resource;
            assert_screen_contains(&mut control, &pane, "all-done").await;
            Some(pane)
        };
        let Some(pane) = seeded.await else {
            panic!("could not seed the find session");
        };
        let (mut state, mut client, mut out) = Box::pin(open_target(&socket, "find")).await;
        assert_eq!(state.mirror.focused_resource, Some(pane.clone()));

        // `nth` 1 is the older of the two, 8000 lines further up.
        crate::attach::find::arm(pane.clone(), "needle".to_owned(), 1);
        let settled = tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                let sidebar = state.sidebar();
                state.settle_find(&mut out, sidebar);
                if state.overlays.copy_search_status().is_some() {
                    break;
                }
                tokio::select! {
                    frame = client.recv() => {
                        let handled =
                            state.on_server_frame(&mut client, &mut out, sidebar, frame).await;
                        assert!(handled.is_ok(), "a frame failed to apply");
                    }
                    () = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
            }
        })
        .await;
        assert!(settled.is_ok(), "the landing never settled");
        assert_eq!(
            state.overlays.copy_search_status().as_deref(),
            Some("?needle 1/2")
        );
        assert!(
            state.mirror.panes[&pane].viewport_scrolled,
            "scrolled up to it"
        );
        server.stop().await;
    });
}
