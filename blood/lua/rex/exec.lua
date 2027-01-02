-- rex.exec and rex.exec.start: programs from a list of words, and never through a shell.

local function log_error(message) host({ op = "log", level = "error", message = message }) end

-- What a program wrote, for the function that wants it.
local function deliver(output)
  local proc = S.procs[output.id]
  local f = proc and proc[output.stderr and "stderr" or "stdout"]
  if type(f) ~= "function" then return end
  local out = pack(run(f, narrow(output.text)))
  if not out[1] then log_error(reason(out[2], out[3])) end
end

local function result(over)
  return {
    code = over.code, signal = over.signal, stdout = narrow(over.stdout or ""), stderr = narrow(over.stderr or ""),
    timed_out = over.timed_out or nil, ok = over.code == 0 and not over.timed_out,
  }
end

local function wait_for(id, seconds)
  local ends = seconds and now() + seconds
  while true do
    local got = host({ op = "wait", id = id, wait = ends and max(0, ends - now()) })
    if got.output then
      deliver(got.output)
    elseif got.event then
      insert(S.pending, got.event)
    elseif got.over then
      return result(got.over)
    else
      return nil, "timeout"
    end
  end
end

local function words_of(argv)
  if type(argv) ~= "table" then return nil, "argv must be a table of strings, got " .. type(argv) end
  for key in pairs(argv) do
    if type(key) ~= "number" then return nil, "argv must be a list of strings, not a table with names" end
  end
  local out = {}
  for i, word in ipairs(argv) do
    if type(word) ~= "string" and type(word) ~= "number" then
      return nil, "argv must be a table of strings, got a " .. type(word) .. " in it"
    end
    out[i] = tostring(word)
  end
  if not out[1] then return nil, "argv is empty" end
  own_rex(out)
  return out
end

-- Each answers what is wrong, if anything is.
local OPTIONS = {}
function OPTIONS.cwd(spec, value) if type(value) == "string" then spec.cwd = value end end
function OPTIONS.env(spec, value)
  if type(value) ~= "table" then return end
  for name, one in pairs(value) do
    name = tostring(name)
    if one == false then
      insert(spec.unset, name)
    elseif type(one) == "string" or type(one) == "number" then
      spec.env[name] = tostring(one)
    else
      return "env " .. name .. " must be a string or false, got " .. type(one)
    end
  end
end
function OPTIONS.clear_env(spec, value) spec.clear = value == true end
function OPTIONS.stdin(spec, value, starts)
  if type(value) == "string" then
    spec.stdin = wide(value)
  elseif value == true and starts then
    spec.keep_stdin = true
  else
    return "stdin must be a string or true, got " .. type(value)
  end
end
function OPTIONS.timeout(spec, value)
  if value == huge then return "invalid duration: inf seconds" end
  if type(value) ~= "number" or not (value > 0) then return "timeout must be more than zero, got " .. tostring(value) end
  spec.timeout = value
end
for _, name in ipairs({ "stdout", "stderr" }) do
  OPTIONS[name] = function(spec, value, starts)
    spec[name] = value == false and "drop" or (type(value) == "function" and starts) and "call" or "keep"
  end
end
function OPTIONS.detach(spec, value) spec.detach = value == true end
function OPTIONS.text() end

local function start(argv, options, starts)
  local words, why = words_of(argv)
  if not words then return nil, why end
  local spec = { op = "exec", argv = words, env = {}, unset = {}, stdout = "keep", stderr = "keep" }
  for key, value in pairs(want_or_nil(options, "table", "rex.exec") or {}) do
    local read = OPTIONS[key]
    if not read or (key == "detach" and not starts) then
      note("warn", caller(), "rex.exec: option " .. quoted(key) .. " is not supported by this version of Rex and was ignored")
    else
      why = read(spec, value, starts)
      if why then return nil, why end
    end
  end
  local id = next_id()
  spec.id = id
  local answer = host(spec)
  if answer.error then return nil, answer.error.message end
  S.procs[id] = { stdout = options and options.stdout, stderr = options and options.stderr }
  local frame = S.frames[#S.frames]
  if frame and not spec.detach then insert(frame.children, id) end
  return id, answer.ok.pid
end

local ids = setmetatable({}, { __mode = "k" })
local function id_of(process)
  return ids[process] or fault("call it with a colon, as in process:wait()")
end

local Process = {}
Process.__index, Process.__metatable = Process, false
function Process.wait(process, seconds)
  if seconds ~= nil and not (type(seconds) == "number" and seconds >= 0 and seconds < huge) then
    fault("invalid duration: " .. tostring(seconds) .. " seconds")
  end
  return wait_for(id_of(process), seconds)
end
function Process.write(process, data)
  local answer = host({ op = "write", id = id_of(process), text = wide(text_of(data, "process:write")) })
  if answer.error then return nil, answer.error.message end
  return true
end
function Process.close_stdin(process) host({ op = "close", id = id_of(process) }) end
function Process.kill(process, signal)
  return host({ op = "kill", id = id_of(process), signal = signal == nil and "SIGTERM" or tostring(signal) }).ok == true
end
function Process.running(process) return host({ op = "running", id = id_of(process) }).ok == true end

rex.exec = setmetatable({
  start = function(argv, options)
    local id, pid = start(argv, options, true)
    if not id then return nil, pid end
    local process = setmetatable({ pid = pid }, Process)
    ids[process] = id
    return process
  end,
}, {
  __call = function(_, argv, options)
    local id, why = start(argv, options, false)
    if not id then return nil, why end
    return wait_for(id)
  end,
})
