-- rex.set, rex.host, rex.match, rex.json, rex.log.

-- Whether the file of a person is loading. A script passes over what only that one can say.
local function declares(what, later)
  if S.kind == "script" then return false end
  if not S.loading then fault("rex." .. what .. ": " .. later) end
  return true
end

local SIMPLE = { boolean = true, string = true, number = true, table = true }

function rex.set(key, value)
  if not declares("set", "settings can only be set while the file loads") then return end
  if type(key) ~= "string" then fault("rex.set: expected the setting's name as a string, got " .. type(key)) end
  local what, source = "rex.set(" .. quoted(key) .. "): ", caller()
  if value == nil then return note("error", source, what .. "expected a value, got nil. Set an item to false to remove it") end
  if not SIMPLE[type(value)] then
    return note("error", source, what .. "a value may only hold tables, strings, numbers and booleans (" .. type(value) .. ")")
  end
  local text, why = encode(value)
  if not text then return note("error", source, what .. why) end
  if value == false then S.settings[key] = nil else S.settings[key] = decode(text) end
end

function rex.host(spec)
  if not declares("host", "hosts can only be declared while the file loads") then return end
  local source = caller()
  if type(spec) ~= "table" then
    return note("error", source, "rex.host: expected a table, got " .. type(spec) .. ", so no host was declared")
  end
  local text = encode(spec)
  local one = text and decode(text)
  if not one or one[1] ~= nil then return note("error", source, "rex.host: expected a table of fields") end
  if type(one.label) ~= "string" then return note("error", source, 'rex.host: member "label" is required') end
  if one.endpoint ~= nil and one.endpoints ~= nil then
    return note("error", source, 'rex.host: set "endpoint" or "endpoints", not both')
  end
  if one.endpoint ~= nil then one.endpoint, one.endpoints = nil, { one.endpoint } end
  if one.endpoints == nil then return note("error", source, 'rex.host: member "endpoints" is required') end
  one.source = source
  insert(S.hosts, one)
end

local function matcher(name, options)
  local one = { matcher = name }
  for key, value in pairs(want_or_nil(options, "table", "rex.match." .. name) or {}) do
    if key ~= "prefix" then fault("rex.match." .. name .. ": unknown option " .. quoted(key)) end
    if type(value) ~= "string" then fault("rex.match." .. name .. ": prefix must be a string") end
    one[key] = value
  end
  return setmetatable(one, { __call = function(_, more) return matcher(name, more) end })
end

rex.match = { uuid = matcher("uuid"), id = matcher("id"), name = matcher("name"), any = matcher("any") }
function rex.match.under(dir)
  if type(dir) ~= "string" then fault("rex.match.under: expected a directory as a string, got " .. type(dir)) end
  if not find(dir, "^[/~]") then fault("rex.match.under needs a directory") end
  return { matcher = "under", dir = dir }
end

rex.json = {}
function rex.json.encode(value, options)
  options = want_or_nil(options, "table", "rex.json.encode")
  return encode(value, options and options.indent)
end
function rex.json.decode(text) return decode(text_of(text, "rex.json.decode")) end

local LEVELS = { debug = true, info = true, warn = true, error = true }

local function shown(value)
  if type(value) == "table" then return encode(value) or "table" end
  return (type(value) == "string" or SIMPLE[type(value)] or value == nil) and tostring(value) or type(value)
end

function rex.log(a, b)
  local level, message = "info", shown(a)
  if b ~= nil then
    level, message = message, shown(b)
    if not LEVELS[level] then fault("rex.log: level must be debug, info, warn or error, got " .. quoted(level)) end
  end
  host({ op = "log", level = level, message = message })
end
