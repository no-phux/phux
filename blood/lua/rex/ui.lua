-- rex.ui.input and rex.ui.pick: questions to the person.

local MOST_ITEMS = 2000
local ICONS = {}
for icon in gmatch("document folder branch terminal code server database package globe link person tag clock star gear plus", "%a+") do ICONS[icon] = true end

local function optional_text(value, what) if value ~= nil then return text_of(value, what) end end

local function question(spec, what)
  want(spec, "table", what)
  if spec.title == nil then fault(what .. ": title is required") end
  local timeout = spec.timeout == nil and 300 or want(spec.timeout, "number", what)
  if not (timeout > 0 and timeout <= 3600) then
    fault(what .. ": timeout must be greater than 0 and at most 3600 seconds, got " .. timeout)
  end
  return {
    title = text_of(spec.title, what), placeholder = optional_text(spec.placeholder, what), value = optional_text(spec.value, what),
    confirm = optional_text(spec.confirm, what), timeout = timeout,
  }
end

local function item_of(value, at)
  if type(value) == "string" then return { id = value, title = value, selected = false } end
  if type(value) ~= "table" then fault(format("%s must be a string or a table, got %s", at, type(value))) end
  if value.id == nil then fault(at .. " needs an id") end
  local icon = optional_text(value.icon, at)
  if icon and not ICONS[icon] then
    note("warn", caller(), "rex.ui.pick: unknown icon " .. quoted(icon) .. " is ignored")
    icon = nil
  end
  local id = text_of(value.id, at)
  return {
    id = id, title = optional_text(value.title, at) or id, subtitle = optional_text(value.subtitle, at), icon = icon,
    detail = optional_text(value.detail, at), selected = value.selected and true or false,
  }
end

local function items_of(list)
  local count, out, seen = #list, {}, {}
  if count > MOST_ITEMS then
    fault(format("rex.ui.pick: items has %d entries, and the most a prompt can list is %d", count, MOST_ITEMS))
  end
  -- The length is where one end is, and something may still stand behind that.
  for key in pairs(list) do
    if not whole(key) then fault("rex.ui.pick: items must be a list indexed from 1") end
    if key < 1 or key > count then
      fault(format("rex.ui.pick: items[%d] is outside the list; use consecutive indices starting at 1", key))
    end
  end
  for i = 1, count do
    local at = format("rex.ui.pick: items[%d]", i)
    out[i] = item_of(list[i], at)
    if seen[out[i].id] then fault(format("%s has the id %s, which an earlier item has too", at, quoted(out[i].id))) end
    seen[out[i].id] = true
  end
  return out
end

local function ask(prompt)
  if S.kind == "config" and S.loading then
    fault("a prompt can only be shown from the body of an action, not while the file loads")
  end
  local got = host({ op = "prompt", prompt = prompt, scope = scope_now() })
  if got.reason then return nil, got.reason, got.detail end
  if got.other then return { text = got.other } end
  return got.text or got.id or got.ids or {}
end

rex.ui = {}
function rex.ui.input(spec)
  local prompt = question(spec, "rex.ui.input")
  prompt.kind = "input"
  return ask(prompt)
end

function rex.ui.pick(spec)
  local prompt = question(spec, "rex.ui.pick")
  prompt.kind, prompt.multiple, prompt.allow_other = "pick", spec.multiple and true or false, spec.allow_other and true or false
  if prompt.multiple and prompt.allow_other then fault("rex.ui.pick: allow_other can't be combined with multiple") end
  if spec.items == nil then fault("rex.ui.pick: items is required") end
  prompt.items = items_of(want(spec.items, "table", "rex.ui.pick: items"))
  return ask(prompt)
end
