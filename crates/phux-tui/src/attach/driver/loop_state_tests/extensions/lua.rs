//! Compatibility exercises the real Lua worker, native keys, Request.scope,
//! native prompts and actual ATTACHED replacement, not a fake dispatcher.
use super::*;

fn lua_package() -> Package {
    let package = Package::new(Vec::new());
    let mut config = std::fs::read_to_string(&package.config).unwrap();
    config.push_str("\n[lua]\ninit = \"init.lua\"\n");
    std::fs::write(&package.config, config).unwrap();
    std::fs::write(
        package.dir.path().join("init.lua"),
        r#"
rex.bind("ctrl+alt+l", "pane.focus_next")
rex.bind("ctrl+alt+k", "client.palette.toggle")
rex.action{ name = "hold_owner", title = "Hold owner", run = function()
  rex.ui.input{ title = "Old owner held" }
  rex.client.queue("client.palette.toggle")
end }
rex.bind("ctrl+alt+p", "hold_owner")
rex.action{ name = "foreign", title = "Foreign", run = function()
  local result, err = rex.session.focus_next_pane{ session_id = "session:foreign" }
  assert(result == nil and err.code == "stale")
  rex.ui.input{ title = "Foreign scope refused" }
end }
rex.bind("ctrl+alt+x", "foreign")
"#,
    )
    .unwrap();
    package
}

#[test]
fn portable_real_lua_owner_preserves_native_actions_and_fences_scope_catalog_and_attach() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("lua-owner.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, foreign) = seed(&socket).await;
        let package = lua_package();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        let (observer, observer_client, _) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-l").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.mirror.focused_resource == Some(b.clone())
        })
        .await;
        assert_eq!(
            observer.mirror.focused_resource,
            Some(a.clone()),
            "Lua affects only its invoking client"
        );
        key(&mut state, &mut client, &mut out, "C-M-x").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        assert!(String::from_utf8_lossy(&out).contains("Foreign scope refused"));
        assert_eq!(state.mirror.focused_resource, Some(b));
        key(&mut state, &mut client, &mut out, "Escape").await;
        key(&mut state, &mut client, &mut out, "C-M-p").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        let old = state.lua.owner.token();
        state.settings.catalog.generation += 1;
        state
            .dispatch_batch(&mut client, &mut out, None, Vec::new())
            .await
            .unwrap();
        assert!(!old.load(std::sync::atomic::Ordering::Acquire) && !state.overlays.asking());
        key(&mut state, &mut client, &mut out, "C-M-l").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.mirror.focused_resource == Some(a.clone())
        })
        .await;
        assert!(
            !state.overlays.palette_visible(),
            "cancelled old-worker continuation cannot open a fresh caller's palette"
        );
        key(&mut state, &mut client, &mut out, "C-M-p").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        let old = state.lua.owner.token();
        let attach = crate::attach::driver::session_io::send_attach(
            &mut client,
            AttachTarget::ByName("foreign".into()),
        )
        .await
        .unwrap();
        let attached = crate::attach::driver::session_io::wait_for_attached(&mut client, attach)
            .await
            .unwrap();
        state
            .on_server_frame(&mut client, &mut out, None, Ok(attached))
            .await
            .unwrap();
        assert!(!old.load(std::sync::atomic::Ordering::Acquire) && !state.overlays.asking());
        drive(&mut state, &mut client, &mut out, |state| {
            state.layout_read_complete && state.mirror.focused_resource == Some(foreign.clone())
        })
        .await;
        key(&mut state, &mut client, &mut out, "C-M-k").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.palette_visible()
        })
        .await;
        state.retire_extensions().await;
        drop((state, client, observer, observer_client));
        join_after_shutdown(shutdown, server).await;
    });
}
