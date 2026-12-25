-- From crates/phux-tui/src/attach/driver/loop_state_tests/extensions/lua.rs.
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
