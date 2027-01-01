-- rex.action, rex.invoke, rex.client.queue.

local function action_of(name)
  for i = #S.actions, 1, -1 do
    if S.actions[i].name == name then return S.actions[i], i end
  end
end

function rex.action(spec)
  if not S.loading then fault("rex.action: an action is defined when the file loads and cannot be added while it runs") end
  want(spec, "table", "rex.action")
  local name = spec.name
  if name == nil then fault("rex.action: name is required") end
  name = text_of(name, "rex.action")
  if not find(name, "^[a-z0-9_]+$") then fault("action name " .. quoted(name) .. " must match [a-z0-9_]+") end
  local what = "rex.action " .. quoted(name)
  if spec.title == nil then fault(what .. ": title is required") end
  if type(spec.run) ~= "function" then fault(what .. ": run must be a function") end
  local one = { name = name, run = spec.run, source = caller(), repeats = spec.repeats and true or false }
  one.title = text_of(spec.title, what)
  one.category = spec.category == nil and "Actions" or text_of(spec.category, what)
  if spec.description ~= nil then one.description = text_of(spec.description, what) end
  if spec.keywords ~= nil then one.keywords = text_of(spec.keywords, what) end
  if spec.args ~= nil then
    -- Blood keeps it: a list with nothing in it is no list any more in Lua.
    local answer = host({ op = "schema", action = name, args = plain(spec.args, what) })
    if answer.error then fault(what .. ": " .. answer.error.message) end
    one.takes = true
  end
  local _, had = action_of(name)
  if had then
    note("warn", one.source, "action " .. quoted(name) .. " is defined twice; the later definition wins")
    remove(S.actions, had)
  end
  insert(S.actions, one)
end

local function perform(name, args, scope)
  local answer = host({ op = "perform", action = name, args = args, scope = scope })
  return answer.error and failure(answer)
end

-- Runs one of the file's own. Answers what it gave, or nil and why not.
local function run_action(name, args, scope)
  local action = action_of(name)
  if not action then return nil, "unknown action " .. quoted(name) end
  if action.takes then
    local answer = host({ op = "check", action = name, args = args })
    if answer.error then return nil, answer.error.message end
  end
  if S.depth >= 16 then return nil, "rex.invoke: recursion limit 16 exceeded invoking " .. quoted(name) end
  S.depth = S.depth + 1
  local out, frame = work({ scope = scope, queue = {} }, action.run, context(scope), args)
  S.depth = S.depth - 1
  if not out[1] then return nil, reason(out[2], out[3]) end
  for _, one in ipairs(frame.queue) do
    local why = perform(one.action, one.args, scope)
    if why then return nil, one.action .. ": " .. why end
  end
  local value = out[2]
  if value == nil or value == true then return nil end
  local text, why = encode(value)
  if not text then return nil, why end
  return (decode(text))
end

function rex.invoke(name, args)
  name = text_of(name, "rex.invoke")
  if S.loading and S.kind == "config" then
    note("warn", caller(), "rex.invoke: an action invoked while the file loads has no session or client")
  end
  args = args_of(args)
  local scope = scope_now()
  if action_of(name) then return run_action(name, args, scope) end
  if S.kind ~= "script" then return nil, "unknown action " .. quoted(name) end
  local answer = host({ op = "invoke", action = name, args = args, scope = scope })
  if answer.error then return nil, failure(answer) end
  return answer.ok
end

rex.client = {}
function rex.client.queue(name, args)
  if type(name) ~= "string" then fault("rex.client.queue: action name is required") end
  args = args_of(args, "rex.client.queue")
  local denied = may_call(name, args)
  if denied then fault("rex.client.queue: " .. denied) end
  if S.kind == "script" then
    local why = perform(name, args, scope_now())
    if why then fault("rex.client.queue: performing " .. quoted(name) .. ": " .. why) end
    return
  end
  for i = #S.frames, 1, -1 do
    local queue = S.frames[i].queue
    if queue and not S.loading then
      insert(queue, { action = name, args = args })
      return
    end
  end
  fault("rex.client.queue: no client to perform " .. quoted(name) .. ": nothing is being invoked")
end
