-- rex.bind, rex.unbind, rex.mode, rex.bindings, rex.modes.

-- The one form of a key: { mode, key, text }.
local function key_of(text, source)
  local answer = host({ op = "key", text = text })
  if answer.error then note("error", source, answer.error.message) end
  return answer.ok
end

local function may_call(name, args)
  local answer = S.limited and host({ op = "may", call = name, args = args }) or {}
  return answer.error and answer.error.message
end

function rex.bind(key, target, args)
  key = text_of(key, "rex.bind")
  if S.kind == "script" then return end
  local kind = type(target)
  if not S.loading and kind ~= "function" then
    fault("rex.bind: a binding to an action is read when the file loads and cannot be added while it runs")
  end
  local source = caller()
  local spec = key_of(key, source)
  if not spec then return end
  local bound = { key = spec, source = source }
  if kind == "string" then
    bound.action = target
    if args ~= nil then bound.args = plain(args, "rex.bind") end
    local denied = may_call(target, bound.args or {})
    if denied then return note("error", source, "rex.bind " .. quoted(key) .. ": " .. denied) end
  elseif kind == "function" then
    if spec.mode then
      fault("rex.bind: " .. quoted(key) .. " binds a function, but a binding in a mode can only bind an action by name, so define one with rex.action and bind that")
    end
    bound.fn = target
  else
    fault("rex.bind: expected an action name or a function, got " .. kind)
  end
  bound.id = next_id()
  insert(S.bindings, bound)
end

-- Takes out of a list what `test` says yes to, and counts it.
local function take_out(list, test)
  local count = 0
  for i = #list, 1, -1 do
    if test(list[i]) then
      remove(list, i)
      count = count + 1
    end
  end
  return count
end

local function unbind_mode(mode)
  take_out(S.modes, function(one) return one.name == mode end)
  take_out(S.unbound, function(key) return key.mode == mode end)
  return take_out(S.bindings, function(one) return one.key.mode == mode end)
end

local function unbind_row(row)
  if not S.loading then
    fault("rex.unbind: a mode or a binding from rex.bindings is removed while the file loads and cannot be removed while it runs")
  end
  if row._id == nil and type(row.mode) == "string" then return unbind_mode(row.mode) end
  local id = row._id
  local count = take_out(S.bindings, function(one) return one.id == id end)
  if count == 0 then fault("rex.unbind: this binding from rex.bindings was already removed") end
  return count
end

function rex.unbind(key, target)
  if S.kind == "script" then return 0 end
  if type(key) == "table" then return unbind_row(key) end
  if type(key) ~= "string" then fault("rex.unbind: expected a key, a binding or { mode = name }, got " .. type(key)) end
  local is_function = type(target) == "function"
  if not S.loading and not is_function then
    fault("rex.unbind: a binding to an action is removed while the file loads and cannot be removed while it runs")
  end
  local spec = key_of(key, caller())
  if not spec then return 0 end
  local count = take_out(S.bindings, function(one)
    return one.key.text == spec.text and (target == nil or target == one.action or (is_function and rawequal(target, one.fn)))
  end)
  if not is_function then insert(S.unbound, spec) end
  return count
end

function rex.mode(name, options)
  if S.kind == "script" then return end
  if not S.loading then fault("rex.mode: a mode is declared when the file loads and cannot be declared while it runs") end
  want(name, "string", "rex.mode")
  want_or_nil(options, "table", "rex.mode")
  local exclusive = options and options.exclusive
  if exclusive ~= nil and type(exclusive) ~= "boolean" then
    fault('rex.mode: option "exclusive" must be a boolean, got ' .. type(exclusive))
  end
  local one = { name = name, exclusive = exclusive or false, source = caller() }
  for i, had in ipairs(S.modes) do
    if had.name == name then
      S.modes[i] = one
      return
    end
  end
  insert(S.modes, one)
end

-- Those that were declared, and then those that only a binding names.
local function all_modes()
  local all, seen = {}, {}
  for _, one in ipairs(S.modes) do
    seen[one.name] = true
    insert(all, one)
  end
  for _, one in ipairs(S.bindings) do
    local name = one.key.mode
    if name and not seen[name] then
      seen[name] = true
      insert(all, { name = name, exclusive = false, source = one.source })
    end
  end
  return all
end

local function only_at_load(what)
  if not S.loading then fault(format("rex.%s: %s are listed while the file loads and cannot be listed while it runs", what, what)) end
end

function rex.bindings(filter)
  only_at_load("bindings")
  filter = want_or_nil(filter, "table", "rex.bindings") or {}
  local key, mode, action = filter.key, filter.mode, filter.action
  if key ~= nil then
    local answer = host({ op = "key", text = text_of(key, "rex.bindings") })
    local spec = answer.ok
    local why = answer.error and answer.error.message or spec.mode and format("put mode %s in the `mode` field, not in `key`", quoted(spec.mode))
    if why then
      note("error", caller(), "rex.bindings: " .. why)
      return {}
    end
    key = spec.key
  end
  local out = {}
  for _, one in ipairs(S.bindings) do
    if (key == nil or key == one.key.key) and (mode == nil or mode == one.key.mode) and (action == nil or action == one.action) then
      insert(out, { key = one.key.key, mode = one.key.mode, action = one.action, args = one.args and plain(one.args), fn = one.fn, source = one.source, _id = one.id })
    end
  end
  return out
end

function rex.modes()
  only_at_load("modes")
  local out = {}
  for i, one in ipairs(all_modes()) do out[i] = { name = one.name, exclusive = one.exclusive, source = one.source } end
  return out
end
