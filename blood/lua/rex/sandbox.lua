-- The libraries of a script that may not do everything. Blood says what it may: here it is only asked.

-- Why it may not, or nil. `how` is read or write.
local function denied(how, path)
  local answer = host({ op = "may", [how] = path })
  return answer.error and answer.error.message
end
local function no_native(what) return host({ op = "may", native = what }).error.message end

local function path_of(path)
  if type(path) == "number" then return tostring(path) end
  if type(path) == "string" then return path end
end

local function hold_files()
  local lines, input, output = io.lines, io.input, io.output
  io.open = function(path, mode)
    path, mode = path_of(path), mode == nil and "r" or tostring(mode)
    local why = path and ((find(mode, "[r+]") and denied("read", path)) or (find(mode, "[wa+]") and denied("write", path)))
    if why then return nil, why end
    return open_file(path, mode)
  end
  local function held(f, how)
    return function(file, ...)
      local path = path_of(file)
      local why = path and denied(how, path)
      if why then fault(why) end
      return f(path or file, ...)
    end
  end
  io.lines, io.input, io.output = held(lines, "read"), held(input, "read"), held(output, "write")
  local remove_file, rename, tmpname = os.remove, os.rename, os.tmpname
  os.remove = function(path)
    path = path_of(path)
    local why = path and denied("write", path)
    if why then return nil, why end
    return remove_file(path)
  end
  os.rename = function(from, to)
    from, to = path_of(from), path_of(to)
    local why = from and to and (denied("write", from) or denied("write", to))
    if why then return nil, why end
    return rename(from, to)
  end
  os.tmpname = function()
    local path = tmpname()
    local why = denied("write", path)
    if why then
      -- Lua has made the file, to keep the name.
      remove_file(path)
      fault(why)
    end
    return path
  end
  os.exit = function() fault("capability denied: exec: os.exit would end the program running this Lua; return or error instead") end
end

-- The code of a file as a function. A compiled one runs outside every check.
local function chunk_of(path)
  local why = S.limited and denied("read", path)
  if why then return nil, why end
  local file, missing = open_file(path, "rb")
  if not file then return nil, "cannot open " .. missing end
  local code, unread = read_from(file, "*a")
  close_file(file)
  if not code then return nil, "cannot read " .. path .. ": " .. tostring(unread) end
  if sub(code, 1, 1) == "\27" and S.limited then return nil, no_native("a precompiled chunk") end
  return loadstring((gsub(code, "^#[^\n]*", "")), "@" .. path)
end

local function search(name)
  name = text_of(name, "require")
  local tried = ""
  for template in gmatch(tostring(package.path), "[^;]+") do
    local path = gsub(template, "%?", (gsub(gsub(name, "%.", "/"), "%%", "%%%%")))
    local no = denied("read", path)
    local file = not no and open_file(path, "rb")
    if file then
      close_file(file)
      local f, why = chunk_of(path)
      if f then return f end
      fault(format("error loading module '%s' from file '%s':\n\t%s", name, path, why))
    end
    tried = tried .. "\n\t" .. (no or "no file '" .. path .. "'")
  end
  return tried
end

local function hold_code()
  local function text_only(code, name)
    if sub(code, 1, 1) == "\27" then return nil, no_native("a precompiled chunk") end
    return loadstring(code, name)
  end
  globals.loadstring = function(code, name) return text_only(text_of(code, "loadstring"), name) end
  globals.load = function(reader, name)
    want(reader, "function", "load")
    local parts = {}
    while true do
      local part = reader()
      if type(part) ~= "string" or part == "" then break end
      insert(parts, part)
    end
    return text_only(concat(parts), name == nil and "=(load)" or name)
  end
  globals.loadfile = function(path)
    if path == nil then return nil, "capability denied: fs.read: reading Lua from standard input needs read = true" end
    return chunk_of(text_of(path, "loadfile"))
  end
  globals.dofile = function(path)
    local f, why = globals.loadfile(path)
    if not f then error(why, 0) end
    return f()
  end
  package.loaders[2] = search
  for i = 3, 4 do
    package.loaders[i] = function(name) return format("\n\tno C module '%s': %s", tostring(name), no_native("a C module")) end
  end
  package.loadlib = function() return nil, no_native("package.loadlib"), "open" end
  -- What is called when something is thrown away is counted by no limit.
  globals.newproxy = nil
  debug.getmetatable(io.stdout).__metatable = false
  for name in pairs(debug) do
    if name ~= "getinfo" and name ~= "traceback" then debug[name] = nil end
  end
end
