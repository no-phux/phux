//! Compatibility exercises the real Lua worker, native keys, Request.scope,
//! native prompts and actual ATTACHED replacement, not a fake dispatcher.
use super::*;

fn lua_package() -> Package {
    package_with(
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
}

fn package_with(script: &str) -> Package {
    let package = Package::new(Vec::new());
    let mut config = std::fs::read_to_string(&package.config).unwrap();
    config.push_str("\n[lua]\ninit = \"init.lua\"\n");
    std::fs::write(&package.config, config).unwrap();
    std::fs::write(package.dir.path().join("init.lua"), script).unwrap();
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

struct LuaAttach {
    socket: std::path::PathBuf,
    state: SessionLoop,
    client: Connection,
    out: Vec<u8>,
    a: ResourceId,
    b: ResourceId,
}

async fn with_lua<F>(script: &str, test: impl FnOnce(LuaAttach) -> F)
where
    F: Future<Output = ()>,
{
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("lua-parity.sock");
    let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
    drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
    let (a, b, _) = seed(&socket).await;
    let package = package_with(script);
    let (mut state, client, out) = Box::pin(open(&socket)).await;
    package.install(&mut state);
    Box::pin(test(LuaAttach {
        socket,
        state,
        client,
        out,
        a,
        b,
    }))
    .await;
    drop(package);
    join_after_shutdown(shutdown, server).await;
}

#[test]
fn lua_moves_a_pane_in_the_requested_direction() {
    phux_server_testkit::run_local(with_lua(
        r#"rex.bind("ctrl+alt+m", "pane.move", { direction = "right" })"#,
        |LuaAttach {
             mut state,
             mut client,
             mut out,
             a,
             b,
             socket,
             ..
         }| async move {
            key(&mut state, &mut client, &mut out, "C-M-m").await;
            drive(&mut state, &mut client, &mut out, |state| {
                crate::layout::leaves(
                    state.mirror.workspace.groups[0]
                        .state
                        .tree
                        .as_ref()
                        .unwrap(),
                ) == [b.clone(), a.clone()]
            })
            .await;
            assert_eq!(state.mirror.focused_resource, Some(a.clone()));
            let (observer, _, _) = Box::pin(open(&socket)).await;
            assert_eq!(
                crate::layout::leaves(
                    observer.mirror.workspace.groups[0]
                        .state
                        .tree
                        .as_ref()
                        .unwrap()
                ),
                [b, a],
            );
        },
    ));
}

#[test]
fn lua_renames_the_pane_that_opened_the_prompt() {
    phux_server_testkit::run_local(with_lua(
        r#"rex.bind("ctrl+alt+r", "pane.rename")"#,
        |LuaAttach {
             mut state,
             mut client,
             mut out,
             a,
             socket,
             ..
         }| async move {
            key(&mut state, &mut client, &mut out, "C-M-r").await;
            drive(&mut state, &mut client, &mut out, |state| {
                state.overlays.asking()
            })
            .await;
            assert!(String::from_utf8_lossy(&out).contains("Rename pane"));
            for ch in [
                "End",
                "Backspace",
                "Backspace",
                "Backspace",
                "Backspace",
                "Backspace",
                "l",
                "u",
                "a",
                "Enter",
            ] {
                key(&mut state, &mut client, &mut out, ch).await;
            }
            drive(&mut state, &mut client, &mut out, |state| {
                state.mirror.panes[&a].display_label().as_deref() == Some("lua")
            })
            .await;
            let (observer, _, _) = Box::pin(open(&socket)).await;
            assert_eq!(
                observer.mirror.panes[&a].display_label().as_deref(),
                Some("lua")
            );
        },
    ));
}

#[test]
fn lua_closes_the_popup_by_its_returned_layer_id() {
    phux_server_testkit::run_local(with_lua(
        r#"
rex.action{ name = "layer", title = "Layer", run = function()
  local layer, err = rex.session.new_layer{ layout = { block = {
    options = { command = { "/bin/cat" } }
  } } }
  assert(layer, tostring(err))
  assert(layer.layer_id and layer.block_ids and #layer.block_ids == 1)
  local wrong, missing = rex.session.close_layer{ layer_id = "layer:float/block:0" }
  assert(not wrong and tostring(missing):find("not_found", 1, true))
  local closed, close_error = rex.session.close_layer{ layer_id = layer.layer_id }
  assert(closed, tostring(close_error))
  rex.ui.input{ title = "Layer closed by id" }
end }
rex.bind("ctrl+alt+k", "layer")
"#,
        |LuaAttach {
             mut state,
             mut client,
             mut out,
             a,
             ..
         }| async move {
            key(&mut state, &mut client, &mut out, "C-M-k").await;
            drive(&mut state, &mut client, &mut out, |state| {
                state.overlays.asking()
            })
            .await;
            assert!(String::from_utf8_lossy(&out).contains("Layer closed by id"));
            assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
            assert_eq!(state.mirror.focused_resource, Some(a));
        },
    ));
}

#[test]
fn lua_activates_a_new_window_only_in_the_invoking_client() {
    phux_server_testkit::run_local(with_lua(
        r#"
rex.action{ name = "window", title = "Window", run = function()
  local options = { command = { "/bin/cat" } }
  local window, err = rex.session.new_window{ window_label = "Created by Lua",
    layout = { split = { direction = "horizontal",
      before = { block = { options = options } },
      after = { block = { options = options } }
    } } }
  assert(window and window.window_id and #window.block_ids == 2, tostring(err))
  local background, background_error = rex.session.new_window{ window_label = "Background",
    focus = false, options = { command = { "/bin/cat" } } }
  assert(background and background.window_id, tostring(background_error))
  rex.ui.input{ title = "New windows returned" }
end }
rex.bind("ctrl+alt+w", "window")
"#,
        |LuaAttach {
             mut state,
             mut client,
             mut out,
             a,
             socket,
             ..
         }| async move {
            let (mut observer, mut observer_client, mut observer_out) =
                Box::pin(open(&socket)).await;
            key(&mut state, &mut client, &mut out, "C-M-w").await;
            drive(&mut state, &mut client, &mut out, |state| {
                state.overlays.asking()
            })
            .await;
            let workspace = &state.mirror.workspace;
            let window = &workspace.groups[workspace.active];
            assert_eq!(window.name, "Created by Lua");
            let panes = crate::layout::leaves(window.state.tree.as_ref().unwrap());
            assert_eq!(state.mirror.focused_resource.as_ref(), panes.first());
            drive(
                &mut observer,
                &mut observer_client,
                &mut observer_out,
                |state| state.mirror.workspace.groups.len() == 3,
            )
            .await;
            assert_eq!(observer.mirror.focused_resource, Some(a));
        },
    ));
}
