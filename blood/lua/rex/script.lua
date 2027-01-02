-- What only a script has: rex.on, rex.wait, rex.sleep, rex.stop, rex.after, rex.every, and its loop.

local MOST_TIMERS = 1024
local LOST = "server went away"
local api = {}

local function seconds_of(value, what)
  if type(value) ~= "number" then fault(format("%s: expected a number, got %s", what, type(value))) end
  if not (value >= 0 and value < 1e10) then fault("invalid duration: " .. value .. " seconds") end
  return value
end

local function listen()
  if S.listens then return end
  local answer = host({ op = "listen", all = not S.heard, sessions = S.heard })
  if answer.error then fault(failure(answer)) end
  S.listens = true
end

-- phux looks for ports only when it is asked. So a script that wants to hear of them asks again and again.
local PORTS = "terminal.ports_changed"
local PORTS_EVERY = 2
local TERMINAL = "com.superlogical.terminal"

local function ports_now()
  local out = {}
  local sessions = S.heard
  if not sessions then
    sessions = {}
    for _, one in ipairs((rex.call("session.list") or {}).sessions or {}) do insert(sessions, one.session_id) end
  end
  for _, session in ipairs(sessions) do
    for _, block in ipairs((rex.call("session.list_blocks", { session_id = session }) or {}).blocks or {}) do
      local at = { session_id = session, block_id = block.block_id }
      local said = block.creator_name == TERMINAL and rex.block.call(TERMINAL, "ports", at)
      if said then out[block.block_id] = { at = at, said = said, text = rex.json.encode(said) } end
    end
  end
  return out
end

-- What is there at first is no news.
local function look_at_ports()
  if not S.ports or now() < S.ports.due then return end
  local all, before = ports_now(), S.ports.all
  S.ports = { due = now() + PORTS_EVERY, all = all }
  for id, one in pairs(before and all or {}) do
    if one.text ~= (before[id] or {}).text and (before[id] or one.said.ports[1]) then
      insert(S.pending, { name = PORTS, session_id = one.at.session_id, block_id = id, fields = one.said })
    end
  end
end

local function wants(event)
  if event ~= PORTS or S.ports then return end
  S.ports = { due = 0 }
  look_at_ports()
end

-- The earlier of that time and when to look at the ports again.
local function or_ports(time) return S.ports and min(time or huge, S.ports.due) or time end

function api.on(event, f)
  event = text_of(event, "rex.on")
  want(f, "function", "rex.on")
  if not S.loading then fault("rex.on: handlers are registered while the script loads") end
  listen()
  wants(event)
  insert(S.handlers, { event = event, f = f })
end

function api.stop(code)
  if code == nil then code = 0 elseif not whole(code) then fault("rex.stop: code must be an integer, got " .. type(code)) end
  S.stop = code
  error(STOP, 0)
end

-- The next that came, or nil when nothing did for so long. Without a time it waits for as long as it takes.
local function next_message(wait)
  if S.pending[1] then return { event = remove(S.pending, 1) } end
  return host({ op = "next", wait = wait })
end

function api.sleep(seconds)
  want(seconds, "number", "rex.sleep")
  if seconds > 0 then host({ op = "sleep", wait = seconds_of(seconds, "rex.sleep") }) end
end

local function same(a, b)
  if type(a) ~= "table" or type(b) ~= "table" then return a == b end
  for key, value in pairs(a) do if not same(value, b[key]) then return false end end
  for key in pairs(b) do if a[key] == nil then return false end end
  return true
end

local function scope_of(event)
  return { origin = "event", session_id = event.session_id, block_id = event.block_id }
end

local function accepts(filter, event)
  if filter == nil then return true end
  if type(filter) == "function" then return filter(plain(event.fields or {}), context(scope_of(event))) == true end
  for key, value in pairs(filter) do
    local got = (event.fields or {})[key]
    if got == nil and (key == "session_id" or key == "block_id") then got = event[key] end
    if not same(got, value) then return false end
  end
  return true
end

-- News of ports waits with all other news, where rex.wait does not look.
local function take_ports(name)
  for i, event in ipairs(name == PORTS and S.pending or {}) do
    if event.name == PORTS then return { event = remove(S.pending, i) } end
  end
end

function api.wait(name, filter, seconds)
  if type(name) ~= "string" then fault("rex.wait: name must be a string, got " .. type(name)) end
  if type(filter) == "number" and seconds == nil then filter, seconds = nil, filter end
  if filter ~= nil and type(filter) ~= "table" and type(filter) ~= "function" then
    fault("rex.wait: filter must be a table or a function, got " .. type(filter))
  end
  listen()
  wants(name)
  local ends = type(seconds) == "number" and now() + seconds_of(max(seconds, 0), "rex.wait")
  local passed, found = {}, nil
  -- What came before and was not for this one waits for its handler.
  while not found do
    local left = ends and ends - now()
    if left and left <= 0 then break end
    look_at_ports()
    local wake = or_ports(ends)
    local got = take_ports(name) or host({ op = "next", wait = wake and max(0, wake - now()) or nil })
    if got.lost then fault("rex.wait: " .. LOST) end
    if got.output then
      deliver(got.output)
    elseif got.event then
      if got.event.name == name and accepts(filter, got.event) then found = got.event else insert(passed, got.event) end
    end
  end
  for _, event in ipairs(passed) do insert(S.pending, event) end
  if not found then return nil, "timeout" end
  return found.fields or {}, context(scope_of(found))
end

local Timer = {}
Timer.__index, Timer.__metatable = Timer, false
local timer_ids = setmetatable({}, { __mode = "k" })
function Timer.cancel(timer) take_out(S.timers, function(one) return one.id == timer_ids[timer] end) end
function Timer.active(timer)
  for _, one in ipairs(S.timers) do if one.id == timer_ids[timer] then return true end end
  return false
end

local function timer(what, seconds, f, repeats)
  seconds = seconds_of(seconds, what)
  want(f, "function", what)
  if repeats and seconds < 1e-9 then fault("rex.every: interval rounds to zero seconds, got " .. seconds) end
  if #S.timers >= MOST_TIMERS then
    log_error(what .. ": a script can have at most " .. MOST_TIMERS .. " timers")
    S.stop = 1
    error(STOP, 0)
  end
  local one = { id = next_id(), due = now() + seconds, every = repeats and seconds, f = f }
  insert(S.timers, one)
  local handle = setmetatable({}, Timer)
  timer_ids[handle] = one.id
  return handle
end
function api.after(seconds, f) return timer("rex.after", seconds, f, false) end
function api.every(seconds, f) return timer("rex.every", seconds, f, true) end

-- Answers the code when the script ends with this.
local function handle(what, scope, f, ...)
  local out = work({ scope = scope }, f, context(scope), ...)
  if S.stop then return S.stop end
  if out[1] then return end
  log_error(what .. ": " .. reason(out[2], out[3]))
  if S.options.fail_fast then return 1 end
end

local function own_scope(origin)
  return { origin = origin, session_id = S.options.session_id, block_id = S.options.block_id }
end

local function run_due()
  local at, due = now(), {}
  for i = #S.timers, 1, -1 do
    local one = S.timers[i]
    if one.due <= at then
      insert(due, 1, one.f)
      -- Ticks that were missed do not come later.
      if one.every then one.due = at + one.every else remove(S.timers, i) end
    end
  end
  for _, f in ipairs(due) do
    local code = handle("timer", own_scope("timer"), f)
    if code then return code end
  end
end

local function dispatch(event)
  for _, one in ipairs(S.handlers) do
    if one.event == event.name then
      local code = handle(event.name, scope_of(event), one.f, event.fields and plain(event.fields) or {})
      if code then return code end
    end
  end
end

-- Whether the last of the sessions that it hears is gone.
local function ends_with(event)
  if event.name ~= "session_destroyed" or not S.heard then return false end
  local count = take_out(S.heard, function(one) return one == event.session_id end)
  return count > 0 and not S.heard[1]
end

local function until_it_ends()
  local ends = S.options.run_for and now() + S.options.run_for
  while true do
    if S.stop then return S.stop end
    if ends and now() >= ends then return 0 end
    local code = run_due()
    if code then return code end
    local wake = ends
    for _, one in ipairs(S.timers) do wake = min(wake or huge, one.due) end
    if not S.timers[1] and not S.handlers[1] then return 0 end
    look_at_ports()
    wake = or_ports(wake)
    local got = next_message(wake and max(0, wake - now()))
    if got.output then
      deliver(got.output)
    elseif got.event then
      if ends_with(got.event) then return 0 end
      code = dispatch(got.event)
      if code then return code end
    elseif got.lost then
      log_error(LOST)
      return 1
    elseif got.over then
      return 0
    end
  end
end
