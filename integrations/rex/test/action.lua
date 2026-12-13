local action
local request
local result = { window_id = "window:fixture" }
rex = {
  action = function(definition) action = definition end,
  layout = { block = function(spec) return { block = spec } end },
  session = { new_window = function(spec)
    request = spec
    return result
  end },
}

dofile("integrations/rex/phux_chat.lua")
assert(action.name == "phux_chat")
assert(request == nil, "loading must not open a window")

local function check(chat, agent, expected_agent)
  assert(action.run({}, { chat = chat, agent = agent }) == result)
  assert(request.window_label == "phux chat: " .. chat)
  local block = request.layout.block
  assert(block.flavor == "com.superlogical.terminal.shell")
  local expected = { "phux", "chat", "run", chat, "--", expected_agent }
  assert(#block.options.command == #expected)
  for i, argument in ipairs(expected) do
    assert(block.options.command[i] == argument)
  end
end

check("buddy", nil, "codex")
check("project-chat", "/path with spaces/pi", "/path with spaces/pi")

rex.session.new_window = function() return nil, "no session" end
local ok, err = pcall(action.run, {}, { chat = "buddy" })
assert(not ok and err == "no session")
print("Rex action passes phux chat arguments and reports launch failures")
