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
rex.action{ name = "native_view", title = "Native view", run = function()
  local view, err = rex.session.view{}
  assert(view ~= nil, tostring(err))
  rex.ui.input{ title = "Live native host" }
end }
rex.bind("ctrl+alt+v", "native_view")
rex.action{ name = "hold_owner", title = "Hold owner", run = function()
  rex.ui.input{ title = "Old owner held" }
  rex.client.queue("client.palette.toggle")
end }
rex.bind("ctrl+alt+p", "hold_owner")
rex.action{ name = "foreign", title = "Foreign", run = function()
  local result, err = rex.session.focus_next_pane{ session_id = "session:foreign" }
  assert(result == nil and tostring(err):find("code=stale", 1, true))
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
        let (server, socket) = Server::start("lua-owner.sock").await;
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
        key(&mut state, &mut client, &mut out, "C-M-v").await;
        until_asking(&mut state, &mut client, &mut out).await;
        assert!(String::from_utf8_lossy(&out).contains("Live native host"));
        key(&mut state, &mut client, &mut out, "Escape").await;
        key(&mut state, &mut client, &mut out, "C-M-x").await;
        until_asking(&mut state, &mut client, &mut out).await;
        assert!(String::from_utf8_lossy(&out).contains("Foreign scope refused"));
        assert_eq!(state.mirror.focused_resource, Some(b));
        key(&mut state, &mut client, &mut out, "Escape").await;
        key(&mut state, &mut client, &mut out, "C-M-p").await;
        until_asking(&mut state, &mut client, &mut out).await;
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
            !state.overlays.is_active(),
            "cancelled old-worker continuation cannot open a fresh caller's palette"
        );
        key(&mut state, &mut client, &mut out, "C-M-p").await;
        until_asking(&mut state, &mut client, &mut out).await;
        let old = state.lua.owner.token();
        // Real reconnect/session-switch lifetime: the old attach retires and
        // its connection closes BEFORE a fresh attach selects another session.
        // A second ATTACH on an already attached connection is correctly refused.
        state.retire_extensions().await;
        assert!(!old.load(std::sync::atomic::Ordering::Acquire) && !state.overlays.asking());
        drop((state, client));
        let (mut state, mut client, mut out) = Box::pin(open_target(&socket, "foreign")).await;
        package.install(&mut state);
        assert_eq!(state.mirror.focused_resource, Some(foreign));
        assert!(!state.overlays.is_active());
        key(&mut state, &mut client, &mut out, "C-M-k").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.is_active()
        })
        .await;
        assert!(
            String::from_utf8_lossy(&out).contains("Commands"),
            "current owner opened the native palette"
        );
        state.retire_extensions().await;
        drop((state, client, observer, observer_client));
        server.stop().await;
    });
}
