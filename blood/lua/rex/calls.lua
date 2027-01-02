-- rex.session.<method>, rex.call, rex.block.call, rex.layout, rex.servers, rex.server.

-- A script hears the sessions that it attaches to.
local function follow(method, session)
  local heard = S.heard
  if not session or not heard or (method ~= "session.attach" and method ~= "session.detach") then return end
  take_out(heard, function(one) return one == session end)
  if method == "session.attach" then insert(heard, session) end
  if S.listens then host({ op = "listen", sessions = heard }) end
end

-- What a call leaves out of where it is. On another server nothing here means anything.
local function fill(args, method, has_block)
  local scope = scope_now()
  if has_block or find(method, "^session%.") or find(method, "^block%.") then
    if args.session_id == nil then args.session_id = scope.session_id end
    if has_block and args.block_id == nil then args.block_id = scope.block_id end
  end
end

-- Plugins start the `rex` that is in Rex's app. From phux that is phux's own, or they would talk to another program.
local function own_rex(words)
  local dir = S.options and S.options.rex_bin
  if not dir or type(words) ~= "table" then return end
  for i, word in ipairs(words) do
    if type(word) == "string" and (i == 1 and word == "rex" or find(word, "/com%.superlogical%.rex/.*/rex$") or find(word, "/Rex%.app/.*/rex$")) then
      words[i] = dir .. "/rex"
    end
  end
end

local function own_rex_in(layout)
  if type(layout) ~= "table" then return end
  if type(layout.block) == "table" and type(layout.block.options) == "table" then own_rex(layout.block.options.command) end
  if type(layout.split) == "table" then own_rex_in(layout.split.before) own_rex_in(layout.split.after) end
end

local function call(server, method, args, has_block)
  if S.loading and S.kind == "config" then
    local message = method .. ": the configuration file can't call the server while it loads"
    note("warn", caller(), message)
    return nil, message
  end
  args = args_of(args)
  if not server then
    fill(args, method, has_block)
    own_rex_in({ block = args })
    own_rex_in(args.layout)
    for _, one in ipairs(type(args.initial_windows) == "table" and args.initial_windows or {}) do own_rex_in(type(one) == "table" and one.layout) end
  end
  local answer = host({ op = "call", server = server, method = method, args = args })
  if answer.error then return nil, failure(answer) end
  if S.kind == "script" and type(args.session_id) == "string" then follow(method, args.session_id) end
  if answer.ok == nil then return {} end
  return answer.ok
end

local function calls_into(api, server)
  api.session = setmetatable({}, {
    __index = function(_, method)
      method = "session." .. text_of(method, "rex.session")
      return function(args) return call(server, method, args) end
    end,
  })
  function api.call(method, args) return call(server, text_of(method, "rex.call"), args) end
  api.block = {
    call = function(creator, method, args)
      return call(server, text_of(creator, "rex.block.call") .. "." .. text_of(method, "rex.block.call"), args, true)
    end,
  }
  return api
end
calls_into(rex)

function rex.servers()
  return host({ op = "servers" }).ok or {}
end

function rex.server(label)
  label = text_of(label, "rex.server")
  local answer = host({ op = "server", label = label })
  if answer.error then fault(answer.error.message) end
  return calls_into({}, label)
end

rex.layout = {}
function rex.layout.block(spec) return { block = want(spec, "table", "rex.layout.block") } end
for _, direction in ipairs({ "horizontal", "vertical" }) do
  local what = "rex.layout." .. direction
  rex.layout[direction] = function(ratio, before, after)
    want(ratio, "number", what)
    want(before, "table", what)
    want(after, "table", what)
    if not (ratio >= 0 and ratio <= 1) then fault(what .. ": ratio must be between 0 and 1, got " .. ratio) end
    return { split = { direction = direction, ratio = ratio, before = before, after = after } }
  end
end
