-- The commands of `rex` that need no client and no app of Rex. command.sh says what was typed, as a1, a2 and so on.
-- Each ends with the code that Rex ends with: 2 when it was typed wrongly, 3 when there is no such thing, else 1.

local TERMINAL = "com.superlogical.terminal"
local words = {}
while rex.args["a" .. #words + 1] do words[#words + 1] = rex.args["a" .. #words + 1]:sub(2) end

local function stop(code, why)
  io.stderr:write("rex: ", why, "\n")
  rex.stop(code)
end
local function wrong(why) stop(2, why) end

local function ask(method, args)
  local answer, why = rex.call(method, args or {})
  if answer then return answer end
  why = tostring(why)
  stop(why:find("not_found", 1, true) and 3 or 1, why)
end
local function of_terminal(method, args)
  local answer, why = rex.block.call(TERMINAL, method, args)
  return answer or stop(1, tostring(why))
end

-- ---- What was typed ----

local SHORT = { b = "block", s = "session", w = "window", c = "cwd", q = "quiet", v = "verbose", h = "help" }
-- These need no value. All others do.
local SWITCH = { json = true, quiet = true, verbose = true, help = true, focus = true, wait = true, trim = true, unwrap = true,
  wrap = true, all = true, interactive = true, short = true, ["keep-open"] = true, ["if-idle"] = true }

-- The flags by name, the words that are none, and the command after `--`. `plain` ends the flags at the first word.
local function read(from, plain)
  local flags, rest, i = { env = {} }, {}, from
  local function put(name, value)
    if name == "env" then table.insert(flags.env, value) else flags[name] = value end
  end
  while i <= #words do
    local word = words[i]
    local name, value = word:match("^%-%-([%w-]+)=(.*)$")
    if word == "--" then
      return flags, rest, { unpack(words, i + 1) }
    elseif name then
      if SWITCH[name] then value = value ~= "false" end
      put(name, value)
    elseif word:match("^%-%-%w") or word:match("^%-%a$") then
      name = word:match("^%-%-(.+)$") or SHORT[word:sub(2)] or wrong("unknown flag " .. word)
      if SWITCH[name] then put(name, true) else
        i = i + 1
        put(name, words[i] or wrong(word .. " needs a value"))
      end
    elseif word:match("^%-[bswc].") then
      put(SHORT[word:sub(2, 2)], word:sub(3))
    else
      rest[#rest + 1] = word
      if plain then
        for k = i + 1, #words do rest[#rest + 1] = words[k] end
        return flags, rest
      end
    end
    i = i + 1
  end
  return flags, rest
end

local function show(value) print(rex.json.encode(value, { indent = true })) end

-- ---- What it is about ----

local function resolve(name, kind, session)
  local query = { queries = { name }, kinds = { kind } }
  if session then query.scope = { session = session } end
  local found = ask("target.resolve", query).results[1]
  if found.status == "resolved" then return found.target end
  stop(found.status == "ambiguous" and 2 or 3, kind .. " " .. name .. ": " .. tostring(found.reason))
end

-- The pane that this runs in, if it runs in one.
local function here()
  local id = os.getenv("REX_BLOCK") or os.getenv("PHUX_TERMINAL_ID")
  if not id or id == "" then return end
  local found = ask("target.resolve", { queries = { id }, kinds = { "block" } }).results[1]
  return found.status == "resolved" and found.target or nil
end

local function session_of(flags)
  if flags.session then return resolve(flags.session, "session").session_id end
  local own = here()
  if own then return own.session_id end
  local first = ask("session.list").sessions[1]
  return first and first.session_id or stop(3, "no session")
end

-- The view of a session, and the window that is meant.
local function window_of(flags, name)
  local session = session_of(flags)
  local view = ask("session.view", { session_id = session })
  name = name or flags.window
  local own = not name and not flags.session and here()
  local id = name and resolve(name, "window", session).window_id or own and own.window_id or view.active_window_id
  for _, window in ipairs(view.windows) do if window.window_id == id then return window, view end end
  stop(3, "no window")
end

local function block_of(flags, name)
  name = name or flags.block
  if name then return resolve(name, "block", flags.session and session_of(flags)) end
  local own = not flags.session and not flags.window and here()
  if own then return own end
  local window, view = window_of(flags)
  return { session_id = view.session_id, block_id = window.focused_block_id, window_id = window.window_id }
end

-- ---- Something new ----

local SIDES = { right = { "horizontal", "after" }, left = { "horizontal", "before" }, above = { "vertical", "before" }, below = { "vertical", "after" } }

local function percent(flags)
  local n = tonumber(flags.ratio or 50)
  if not n or n < 1 or n > 99 then wrong("--ratio must be from 1 to 99") end
  return n / 100
end

local function block_from(flags, command)
  if flags["keep-open"] then wrong("--keep-open is not available on phux: a pane goes with its program") end
  local options = { cwd = flags.cwd or os.getenv("PWD"), shell = flags.shell }
  command = command or {}
  if flags.env[1] then
    local with = { "env" }
    for _, one in ipairs(flags.env) do with[#with + 1] = one:find("=", 1, true) and one or one .. "=" .. (os.getenv(one) or "") end
    if not command[1] then command = { flags.shell or os.getenv("SHELL") or "/bin/sh" } end
    for _, word in ipairs(command) do with[#with + 1] = word end
    command, options.shell = with, nil
  end
  if command[1] then options.command = command end
  return { block = { label = flags.label, options = options } }
end

-- Shows it to who looks, when somebody does.
local function look_at(flags, session, block)
  if flags.focus ~= false then rex.call("session.focus_block", { session_id = session, block_id = block }) end
end

local function until_exit(block, seconds)
  while true do
    local event = rex.wait("terminal.child_exited", { block_id = block }, seconds)
    if not event then stop(1, "it did not end in time") end
    return event
  end
end

-- Says what was made. With --wait it ends as the program does.
local function made(flags, session, answer, id)
  if flags.json then show(answer) else print(id) end
  if not flags.wait then return end
  local event = until_exit(answer.block_ids[1])
  rex.stop((event.exit_code or 1) % 256)
end

local function new_window(flags, label, command)
  local session = session_of(flags)
  if flags.wait then rex.wait("none", nil, 0) end
  local answer = ask("session.new_window", { session_id = session, window_label = label, layout = block_from(flags, command) })
  look_at(flags, session, answer.block_ids[1])
  return session, answer
end

local function new_split(flags, command, side)
  local way = SIDES[side] or wrong("--split must be right, left, above or below")
  local anchor, share = block_of(flags), percent(flags)
  if flags.wait then rex.wait("none", nil, 0) end
  local answer = ask("session.new_split", { session_id = anchor.session_id, anchor_id = anchor.block_id, direction = way[1], side = way[2],
    ratio = way[2] == "before" and share or 1 - share, layout = block_from(flags, command) })
  look_at(flags, anchor.session_id, answer.block_ids[1])
  made(flags, anchor.session_id, answer, answer.block_ids[1])
end

-- ---- Keys ----

local KEYS = { enter = "\r", ["return"] = "\r", tab = "\t", escape = "\27", esc = "\27", space = " ", backspace = "\127", plus = "+" }
local ARROWS = { up = "A", down = "B", right = "C", left = "D", home = "H", ["end"] = "F" }
local NUMBERED = { insert = 2, delete = 3, page_up = 5, page_down = 6, f5 = 15, f6 = 17, f7 = 18, f8 = 19, f9 = 20, f10 = 21, f11 = 23, f12 = 24 }
local FS = { f1 = "P", f2 = "Q", f3 = "R", f4 = "S" }
local MODS = { shift = 1, alt = 2, opt = 2, option = 2, ctrl = 4, control = 4 }

-- What a terminal sends for a key such as ctrl+c or shift+left.
local function typed(name)
  local mods, key = 0, name
  while true do
    local mod, rest = key:match("^(%a+)%+(.+)$")
    if not mod or not MODS[mod:lower()] then break end
    mods, key = mods + MODS[mod:lower()], rest
  end
  local physical = key:match("^%[Key(%u)%]$") or key:match("^%[Digit(%d)%]$")
  if physical then key = physical:lower() end
  local low = key:lower()
  local shift, alt, ctrl = mods % 2 == 1, mods % 4 >= 2, mods >= 4
  local number = mods > 0 and tostring(mods + 1)
  if ARROWS[low] then return "\27[" .. (number and "1;" .. number or "") .. ARROWS[low] end
  if NUMBERED[low] then return "\27[" .. NUMBERED[low] .. (number and ";" .. number or "") .. "~" end
  if FS[low] then return (number and "\27[1;" .. number or "\27O") .. FS[low] end
  local said = KEYS[low] or (#key == 1 and key) or wrong("unknown key " .. name)
  if low == "tab" and shift then said = "\27[Z" end
  if shift and #key == 1 then said = said:upper() end
  if ctrl then
    local code = said:upper():byte()
    said = said == " " and "\0" or #said == 1 and code >= 64 and code < 96 and string.char(code - 64) or wrong("ctrl goes with no such key: " .. name)
  end
  return alt and "\27" .. said or said
end

-- ---- The commands ----

local function rows(all)
  local wide = {}
  for _, row in ipairs(all) do for i, cell in ipairs(row) do wide[i] = math.max(wide[i] or 0, rex.ui and rex.ui.width and rex.ui.width(cell) or #cell) end end
  for _, row in ipairs(all) do
    local line = {}
    for i, cell in ipairs(row) do line[i] = cell .. (" "):rep(wide[i] - #cell) end
    print((table.concat(line, "  "):gsub("%s+$", "")))
  end
end

local function need(list, n, usage) if #list < n then wrong("usage: rex " .. usage) end end
local function bare(id) return (id:gsub("^%a+:", ""):gsub("^.*/", "")) end

local session, window, block, client = {}, {}, {}, {}

function session.ls(flags)
  local all = ask("session.list")
  if flags.json then return show(all) end
  if flags.quiet then for _, one in ipairs(all.sessions) do print(one.session_id) end return end
  local out = { { "LABEL", "ID" } }
  for _, one in ipairs(all.sessions) do out[#out + 1] = { one.label, bare(one.session_id) } end
  rows(out)
end

function session.new(flags, rest, command)
  local first = { window_label = flags.window, layout = block_from(flags, command) }
  local answer = ask("session.create", { label = rest[1], initial_windows = { first } })
  if flags.json then show(answer) else print(answer.session_id) end
end

function session.inspect(flags, rest)
  flags.session = rest[1] or flags.session
  show(ask("session.view", { session_id = session_of(flags) }))
end

function session.rename(flags, rest)
  need(rest, 1, "session rename [SESSION] LABEL")
  if rest[2] then flags.session = rest[1] end
  ask("session.set_label", { session_id = session_of(flags), label = rest[#rest] })
end

-- All of them are found before the first one ends.
function session.kill(_, rest)
  need(rest, 1, "kill SESSION...")
  local all = {}
  for i, name in ipairs(rest) do all[i] = resolve(name, "session").session_id end
  for _, id in ipairs(all) do ask("session.destroy", { session_id = id }) end
end

function window.ls(flags)
  local view = ask("session.view", { session_id = session_of(flags) })
  if flags.json then return show(view) end
  if flags.quiet then for _, one in ipairs(view.windows) do print(one.window_id) end return end
  local out = { { "#", "LABEL", "ID", "BLOCKS", "ACTIVE" } }
  for i, one in ipairs(view.windows) do
    local count = 0
    for _, layer in ipairs(one.layers) do count = count + #layer.blocks end
    out[#out + 1] = { tostring(i), one.label, bare(one.window_id), tostring(count), one.window_id == view.active_window_id and "*" or "" }
  end
  rows(out)
end

function window.new(flags, rest, command)
  local of, answer = new_window(flags, rest[1], command)
  made(flags, of, answer, answer.window_id)
end

function window.inspect(flags, rest) show((window_of(flags, rest[1]))) end

function window.focus(flags, rest)
  local one, view = window_of(flags, rest[1])
  ask("session.focus_window", { session_id = view.session_id, window_id = one.window_id })
end

function window.rename(flags, rest)
  need(rest, 1, "window rename [WINDOW] LABEL")
  local one, view = window_of(flags, rest[2] and rest[1])
  ask("session.set_window_label", { session_id = view.session_id, window_id = one.window_id, label = rest[#rest] })
end

function window.close(flags, rest)
  need(rest, 1, "window close WINDOW...")
  local all = {}
  for i, name in ipairs(rest) do local one, view = window_of(flags, name); all[i] = { session_id = view.session_id, window_id = one.window_id } end
  for _, one in ipairs(all) do ask("session.close_window", one) end
end

function block.ls(flags)
  local at = { session_id = session_of(flags) }
  local all, view = ask("session.list_blocks", at), ask("session.view", at)
  if flags.json then return show(all) end
  if flags.quiet then for _, one in ipairs(all.blocks) do print(one.block_id) end return end
  local number, out = {}, { { "WINDOW", "ID", "FLAVOR", "LABEL", "PLACEMENT" } }
  for i, one in ipairs(view.windows) do number[one.window_id] = tostring(i) end
  for _, one in ipairs(all.blocks) do out[#out + 1] = { number[one.window_id] or "-", bare(one.block_id), one.flavor, one.label, one.placement } end
  rows(out)
end

function block.inspect(flags, rest)
  local one = block_of(flags, rest[1])
  show(ask("session.describe_block", { session_id = one.session_id, block_id = one.block_id }))
end

function block.types()
  local all = ask("block_creator.list")
  show(all)
end

function block.rename(flags, rest)
  need(rest, 1, "block rename [BLOCK] LABEL")
  local one = block_of(flags, rest[2] and rest[1])
  ask("session.set_block_label", { session_id = one.session_id, block_id = one.block_id, label = rest[#rest] })
end

function block.close(flags, rest)
  need(rest, 1, "block close BLOCK...")
  local all = {}
  for i, name in ipairs(rest) do all[i] = block_of(flags, name) end
  for _, one in ipairs(all) do ask("block.close", { session_id = one.session_id, block_id = one.block_id }) end
end

function block.call(flags, rest)
  need(rest, 2, "block call BLOCK METHOD [ARGS]")
  local one = block_of(flags, rest[1])
  local args = rest[3] and rex.json.decode(rest[3]) or {}
  args.session_id, args.block_id = one.session_id, one.block_id
  show(of_terminal(rest[2], args))
end

function block.send(flags, rest)
  local one = block_of(flags)
  local said = rest[1] and table.concat(rest, " ") or io.read("*a")
  of_terminal("write", { session_id = one.session_id, block_id = one.block_id, data = said })
end

block["send-key"] = function(flags, rest)
  need(rest, 1, "send-key KEY...")
  if flags.action == "release" then return end
  local said = {}
  for i, key in ipairs(rest) do said[i] = typed(key) end
  local one = block_of(flags)
  of_terminal("write", { session_id = one.session_id, block_id = one.block_id, data = table.concat(said) })
end

function block.capture(flags)
  local one = block_of(flags)
  local answer = of_terminal("format", { session_id = one.session_id, block_id = one.block_id, format = flags.format or "text", unwrap = flags.unwrap, trim = flags.trim })
  local said = answer.content or ""
  if flags.trim then said = said:gsub("%s*$", "") end
  io.write(said, said:sub(-1) == "\n" and "" or "\n")
end

local function pair(flags, a, b)
  local one, other = block_of(flags, a), block_of(flags, b)
  if one.session_id ~= other.session_id then wrong("both blocks must be in one session") end
  return one, other
end

function block.move(flags, rest)
  need(rest, 2, "move [BLOCK] DIRECTION ANCHOR")
  local one, anchor = pair(flags, rest[3] and rest[1], rest[#rest])
  local way, share = SIDES[rest[#rest - 1]] or wrong("the direction must be right, left, above or below"), percent(flags)
  ask("session.move_block", { session_id = one.session_id, block_id = one.block_id, anchor_block_id = anchor.block_id, direction = way[1], side = way[2],
    ratio = way[2] == "before" and share or 1 - share })
end

function block.swap(flags, rest)
  need(rest, 2, "swap BLOCK OTHER")
  local one, other = pair(flags, rest[1], rest[2])
  ask("session.swap_blocks", { session_id = one.session_id, block_id = one.block_id, other_block_id = other.block_id })
end

local WAYS = { left = true, right = true, up = true, down = true }

-- A client keeps the focus in phux. With none there, it is enough that the pane is.
local function focus(flags, rest)
  need(rest, 1, "focus TARGET|DIRECTION")
  local name = rest[1]
  if WAYS[name] then return ask("session.focus_direction", { session_id = session_of(flags), direction = name, wrap = flags.wrap }) end
  if name == "next" or name == "prev" then return ask("session.focus_" .. (name == "next" and "next" or "previous") .. "_pane", { session_id = session_of(flags) }) end
  local scope = flags.session and { session = session_of(flags) } or name:match("^%d+$") and { session = session_of(flags) } or nil
  local found = ask("target.resolve", { queries = { name }, kinds = { name:match("^%d+$") and "window" or "block", "window" }, scope = scope }).results[1]
  if found.status ~= "resolved" then stop(found.status == "ambiguous" and 2 or 3, tostring(found.reason)) end
  local to = found.target
  local method = to.kind == "window" and "session.focus_window" or "session.focus_block"
  local _, why = rex.call(method, { session_id = to.session_id, window_id = to.kind == "window" and to.window_id or nil, block_id = to.block_id })
  if why and not tostring(why):find("needs_client", 1, true) then stop(1, tostring(why)) end
end
block.focus = focus

function client.ls(flags)
  local all = ask("client.list")
  if flags.json then return show(all) end
  local out = { { "LABEL", "ID" } }
  for _, one in ipairs(all.clients) do out[#out + 1] = { one.label or "", bare(one.client_id) } end
  rows(out)
end

-- Seconds from 90, 90s, 30m or 2h.
local function seconds(said)
  local n, unit = tostring(said):match("^([%d.]+)([smh]?)$")
  return tonumber(n) and tonumber(n) * ({ [""] = 1, s = 1, m = 60, h = 3600 })[unit] or wrong("no such time: " .. tostring(said))
end

-- A pane goes with its program here, so its end is the end of both.
local function wait(flags, rest)
  need(rest, 1, "wait TARGET")
  rex.wait("none", nil, 0)
  local found = ask("target.resolve", { queries = { rest[1] }, kinds = { "block", "window", "session" }, scope = flags.session and { session = session_of(flags) } or nil }).results[1]
  if found.status ~= "resolved" then stop(found.status == "ambiguous" and 2 or 3, tostring(found.reason)) end
  local to, limit = found.target, flags["for"] and seconds(flags["for"])
  local event
  if to.kind == "block" then event = until_exit(to.block_id, limit)
  elseif to.kind == "window" then event = rex.wait("window_closed", { window_id = to.window_id }, limit)
  else event = rex.wait("session_destroyed", { session_id = to.session_id }, limit) end
  if not event then stop(1, "it did not end in time") end
  if flags.json then print(rex.json.encode(event)) end
  rex.stop(to.kind == "block" and (event.exit_code or 1) % 256 or 0)
end

local function run(flags, rest, command)
  if not (command and command[1]) then command = rest end
  need(command, 1, "run [flags] -- COMMAND...")
  if flags.split then return new_split(flags, command, flags.split) end
  local of, answer = new_window(flags, nil, command)
  if flags.label then ask("session.set_block_label", { session_id = of, block_id = answer.block_ids[1], label = flags.label }) end
  made(flags, of, answer, answer.block_ids[1])
end

local config, server, api = {}, {}, {}
function config.reload() ask("server.config_reload") end
function server.status(flags) show(ask("server.status")) end
function api.call(flags, rest)
  need(rest, 1, "api call METHOD [ARGS]")
  local args = rest[2] and rex.json.decode(rest[2] == "-" and io.read("*a") or rest[2]) or {}
  if flags.session and args.session_id == nil then args.session_id = session_of(flags) end
  show(ask(rest[1], args))
end

local GROUPS = { session = session, window = window, block = block, client = client, config = config, server = server, api = api }
session.list, window.list, block.list, client.list = session.ls, window.ls, block.ls, client.ls
local TOP = {
  ls = session.ls, list = session.ls, new = session.new, kill = session.kill, run = run, focus = focus, wait = wait,
  split = function(flags, _, command) new_split(flags, command, flags.split or "right") end,
  send = block.send, ["send-key"] = block["send-key"], capture = block.capture, move = block.move, swap = block.swap,
  whoami = function() show(ask("server.whoami")) end, version = function() show(ask("server.version")) end,
}

local name, from = words[1], 2
local f = TOP[name]
if GROUPS[name] then
  if not words[2] then wrong(name .. " needs a command") end
  f, name, from = GROUPS[name][words[2]], name .. " " .. words[2], 3
end
if not f then wrong(name .. ": not available on phux") end
f(read(from, name == "send" or name == "block send"))
rex.stop(0)
