local script = rex --[[@as Rex.Script]]
script.on("terminal.bell", function(ctx)
  local pane = ctx.block_id and ctx.block_id:match("^block:(%d+)$")
  if pane and (ctx.session_id or ""):match("^session:agent%-") then
    local result = assert(rex.exec({ "phux", "notify", "--pane", "@" .. pane,
      "--level", "warn", "Agent needs attention" }, { timeout = 2 }))
    assert(result.ok, result.stderr)
  end
end)
