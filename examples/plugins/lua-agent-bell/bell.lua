local script = rex --[[@as Rex.Script]]

-- Session ids are opaque. Look up the current label so renames take effect.
local function is_agent(id)
  local list = rex.call("session.list")
  if not list then return false end
  for _, session in ipairs(list.sessions) do
    if session.session_id == id then return session.label:match("^agent%-") end
  end
end

script.on("terminal.bell", function(ctx)
  local pane = ctx.block_id and ctx.block_id:match("^block:(%d+)$")
  if pane and ctx.session_id and is_agent(ctx.session_id) then
    local result = assert(rex.exec({ "phux", "notify", "--pane", "@" .. pane,
      "--level", "warn", "Agent needs attention" }, { timeout = 2 }))
    assert(result.ok, result.stderr)
  end
end)
