-- The global table `rex`, for the Lua 5.1 that phux runs.
--
-- These files are one chunk. What a script does to its globals must not change what happens here, so all that is used
-- after the start is a local. `core` is what vm.c gives; `host` asks Blood something and waits for the answer.
local core = ...
local run, guard, host, now, encode, decode, wide, narrow = core.run, core.guard, core.host, core.now, core.encode, core.decode, core.wide, core.narrow
local type, pairs, ipairs, select, error = type, pairs, ipairs, select, error
local tostring, tonumber, rawequal, setmetatable = tostring, tonumber, rawequal, setmetatable
local globals, loadstring = _G, loadstring
local format, sub, find, match, gsub, gmatch, byte = string.format, string.sub, string.find, string.match, string.gsub, string.gmatch, string.byte
local insert, remove, concat = table.insert, table.remove, table.concat
local floor, huge, max, min = math.floor, math.huge, math.max, math.min
local getinfo, running = debug.getinfo, coroutine.running
local io, os, debug, package, coroutine = io, os, debug, package, coroutine
local open_file, read_from, close_file = io.open, getmetatable(io.stdout).__index.read, io.close

local rex = {}
-- What the file declared, and what runs. `kind` is `config` for the file of a person and `script` for a script.
local S = {
  kind = "config", loading = false, frames = {}, depth = 0, ids = 0, options = {},
  actions = {}, bindings = {}, unbound = {}, modes = {}, settings = {}, hosts = {}, notes = {},
  handlers = {}, timers = {}, pending = {}, procs = {}, listens = false,
}
local STOP = "\1rex.stop"

local function quoted(s)
  local plain = gsub(tostring(s), '[%c"\\]', function(c)
    if c == "\n" then return "\\n" elseif c == "\t" then return "\\t" elseif c == '"' or c == "\\" then return "\\" .. c end
    return format("\\u{%x}", byte(c))
  end)
  return '"' .. plain .. '"'
end

-- The line of a person's file that is running, and how Lua itself names it.
local function caller()
  for level = 2, 16 do
    local at = getinfo(level, "Sl")
    if not at then return nil end
    if sub(at.source, 1, 1) == "@" and at.currentline > 0 then
      local file = sub(at.source, 2)
      if S.dir and sub(file, 1, #S.dir + 1) == S.dir .. "/" then file = sub(file, #S.dir + 2) else file = match(file, "[^/]*$") end
      return file .. ":" .. at.currentline, at.short_src .. ":" .. at.currentline
    end
  end
end

-- Ends the call with a mistake in the line that made it.
local function fault(message)
  local _, line = caller()
  error(line and line .. ": " .. message or message, 0)
end

local function note(level, source, message)
  insert(S.notes, { level = level, source = source, message = message })
  host({ op = "log", level = level, message = level == "warn" and source and source .. ": " .. message or message })
end

local function want(value, kind, what)
  if type(value) ~= kind then fault(format("%s: expected a %s, got %s", what, kind, type(value))) end
  return value
end

local function want_or_nil(value, kind, what)
  if value ~= nil then want(value, kind, what) end
  return value
end

local function text_of(value, what)
  if type(value) == "number" then return tostring(value) end
  return want(value, "string", what)
end

local function whole(n) return type(n) == "number" and n == floor(n) and n > -huge and n < huge end

-- A copy that nobody else changes.
local function plain(value, what)
  local text, why = encode(value)
  if not text then fault(what and what .. ": " .. why or why) end
  return (decode(text))
end

local function args_of(value, what)
  if value == nil then return {} end
  what = what and what .. ": " or ""
  if type(value) ~= "table" then fault(what .. "arguments must be a table, got " .. type(value)) end
  local all = plain(value)
  if all[1] ~= nil then fault(what .. "arguments must be a table with names") end
  return all
end

local function next_id()
  S.ids = S.ids + 1
  return S.ids
end

local function scope_now()
  local top = S.frames[#S.frames]
  return top and top.scope or { origin = "script" }
end

local function context(scope)
  return { session_id = scope.session_id, block_id = scope.block_id, client_id = scope.client_id, origin = scope.origin, server = scope.server }
end

-- What a failed piece of work says: which limit it passed, or else its error.
local function reason(problem, limit)
  if limit then return limit end
  if type(problem) == "string" then return (gsub(problem, "\nstack traceback:.*", "")) end
  if type(problem) == "number" then return tostring(problem) end
  return "(error object is a " .. type(problem) .. " value)"
end

local function pack(...) return { n = select("#", ...), ... } end

-- Programs live as long as the work that started them.
local function leave(depth)
  local frames, ids = S.frames, {}
  while #frames > depth do
    for _, id in ipairs(remove(frames).children) do insert(ids, id) end
  end
  if ids[1] then host({ op = "stop", ids = ids }) end
end

-- Runs one piece of work. Answers what `core.run` does, and what the work left behind.
local function work(frame, f, ...)
  local depth = #S.frames
  frame.children = {}
  S.frames[depth + 1] = frame
  local out = pack(run(f, ...))
  leave(depth)
  return out, frame
end

local function failure(answer)
  local no = answer.error
  return no.code and format("%s (code=%s)", no.message, no.code) or no.message
end
