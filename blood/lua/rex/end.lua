-- The start, and what Blood can ask for.

local function no_shell(name)
  return function()
    fault(name .. ' is not available in Rex: use rex.exec{ "git", "status" }, which takes an argv table and returns stdout, stderr and the exit code')
  end
end

-- In Rex a script may give a table new keys while it goes through it. Lua 5.1 loses its place then.
local function pairs_of_now(t)
  want(t, "table", "pairs")
  local keys, count, i = {}, 0, 0
  for key in next, t do count = count + 1; keys[count] = key end
  return function()
    while i < count do
      i = i + 1
      local value = rawget(t, keys[i])
      if value ~= nil then return keys[i], value end
    end
  end, t, nil
end

-- Before each line of a program that nobody looks at stands when that was.
local function print_with_time()
  local date, write = os.date, io.write
  globals.print = function(...)
    write(date("!%Y-%m-%dT%H:%M:%SZ "))
    for i = 1, select("#", ...) do write(i > 1 and "\t" or "", tostring((select(i, ...)))) end
    write("\n")
  end
end

-- Nothing of a script may keep a limit from ending it.
local function hold_work()
  if S.holds then return end
  S.holds = true
  globals.pcall, globals.xpcall, coroutine.resume = guard(globals.pcall), guard(globals.xpcall), guard(coroutine.resume)
  if debug.sethook then
    debug.sethook = function() fault("debug.sethook is not available: this Lua runs on a budget, which a hook counts") end
  end
end

local DO = {}

-- { script, args, session_id, block_id, all, run_for, fail_fast, quiet, stamps, limited, rex_bin, instructions, memory }
function DO.start(options)
  S.options, S.limited = options, options.limited
  if options.script then
    S.kind = "script"
    if not options.all then S.heard = { options.session_id } end
    rex.args, rex.session_id, rex.block_id = options.args or {}, options.session_id, options.block_id
    for name, f in pairs(api) do rex[name] = f end
  else
    function rex.on(event, f)
      text_of(event, "rex.on")
      want(f, "function", "rex.on")
      if not S.loading then fault("rex.on: handlers are registered while the script loads") end
      note("warn", caller(), "rex.on here hears nothing. Handlers run from scripts started with `phux lua do`")
    end
  end
  globals.rex = rex
  -- In Rex it goes on while a script waits, so scripts measure their deadlines with it.
  local began = now()
  os.clock = function() return now() - began end
  globals.pairs = pairs_of_now
  io.popen, os.execute = no_shell("io.popen"), no_shell("os.execute")
  if options.quiet then
    io.stdout = io.output("/dev/null")
    globals.print = function() end
  elseif options.script then
    -- C keeps back what goes to a pipe or a file until it has 4 KB of it.
    io.stdout:setvbuf("line")
  end
  if options.stamps then print_with_time() end
  if options.rex_bin then
    local getenv, dir = os.getenv, options.rex_bin
    os.getenv = function(name)
      local value = getenv(name)
      if name == "REX_BIN_DIR" then return dir or value end
      -- The pane that a script runs in has its number in phux's own variable.
      local pane = name == "REX_BLOCK" and not value and getenv("PHUX_TERMINAL_ID")
      return pane and pane ~= "" and "block:" .. pane or value
    end
  end
  if options.limited then
    hold_files()
    hold_code()
  end
  core.limit(options.instructions or 0, options.memory or 0)
  if (options.instructions or 0) + (options.memory or 0) > 0 then hold_work() end
end

local function search_in(path)
  S.dir = match(path, "^(.*)/[^/]*$") or "."
  if S.dir == "" then S.dir = "/" end
  package.path = format("%s/?.lua;%s/?/init.lua;%s", S.dir, S.dir, package.path)
end

-- { path } or { name, code }
local function code_of(what)
  if what.code then return loadstring(what.code, (what.op == "load" and "@" or "=") .. what.name) end
  search_in(what.path)
  return chunk_of(what.path)
end

-- Loads the file of a person. Answers all that it declared, also when it stopped halfway.
function DO.load(what)
  if (what.seconds or 0) > 0 then hold_work() end
  core.within(what.seconds or 0)
  S.loading = true
  local f, why = code_of(what)
  if f then
    local out = work({ scope = { origin = "script" } }, f)
    why = not out[1] and reason(out[2], out[3]) or nil
  end
  S.loading = false
  core.within(0)
  local actions, bindings = {}, {}
  for i, one in ipairs(S.actions) do
    actions[i] = { name = one.name, title = one.title, description = one.description, category = one.category, keywords = one.keywords, takes = one.takes, source = one.source }
  end
  for i, one in ipairs(S.bindings) do
    bindings[i] = { key = one.key, action = one.action, args = one.args, source = one.source, id = one.id }
  end
  return { error = why, actions = actions, bindings = bindings, unbound = S.unbound, modes = all_modes(), settings = S.settings, hosts = S.hosts, notes = S.notes }
end

-- { name, args, scope }
function DO.action(what)
  local value, why = run_action(what.name, what.args or {}, what.scope)
  return { result = value, error = why }
end

-- { key, scope, prefix }: the newest function of the key that says that it took it is the last.
function DO.press(what)
  local all = {}
  for i = #S.bindings, 1, -1 do
    local one = S.bindings[i]
    if one.fn and one.key.text == what.key then insert(all, one) end
  end
  for _, one in ipairs(all) do
    local out = work({ scope = what.scope }, one.fn, context(what.scope), { keybinding = one.key.key, prefix = what.prefix })
    if not out[1] then return { error = reason(out[2], out[3]) } end
    if out[2] == true then return { result = true } end
  end
  return { result = false }
end

-- { path } or { name, code }: runs until nothing is left to wait for.
function DO.script(what)
  S.loading = true
  local f, why = code_of(what)
  if not f then return { code = 1, error = why } end
  local out = work({ scope = own_scope("script") }, f)
  S.loading = false
  if S.stop then return { code = S.stop } end
  if not out[1] then return { code = 1, error = reason(out[2], out[3]) } end
  if S.handlers[1] or S.timers[1] then return { code = until_it_ends() } end
  local text = encode(out[2])
  return { code = 0, result = text and decode(text) }
end

return function(asked)
  local f = DO[asked.op]
  -- It says what the script may do, so there is one and no more.
  if asked.op == "start" then DO.start = nil end
  return f and f(asked) or {}
end
