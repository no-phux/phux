-- Load from init.lua with require("sessions"). No server call until invoked.
rex.action {
  name = "pick_session",
  title = "Switch session by name",
  run = function()
    local sessions = assert(rex.call("session.list")).sessions
    ---@type Rex.PickItem[]
    local items = {}
    for _, s in ipairs(sessions) do
      items[#items + 1] = { id = s.session_id, title = s.label }
    end
    table.sort(items, function(a, b) return a.title < b.title end)
    local id = rex.ui.pick { title = "Switch session", items = items }
    if type(id) == "string" then
      rex.client.queue("session.select", { session_id = id })
    end
  end,
}
rex.bind("ctrl+alt+s", "pick_session")
