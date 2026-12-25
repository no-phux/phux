-- From crates/phux-tui/src/attach/driver/loop_state_tests/extensions/lua.rs.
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
