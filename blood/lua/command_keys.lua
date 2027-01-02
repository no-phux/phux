-- The keys of `rex send-key`. vm.c puts this before command.lua, and both are one script.

local KEYS = { enter = "\r", ["return"] = "\r", tab = "\t", escape = "\27", esc = "\27", space = " ", backspace = "\127", plus = "+" }
local ARROWS = { up = "A", down = "B", right = "C", left = "D", home = "H", ["end"] = "F" }
local NUMBERED = { insert = 2, delete = 3, page_up = 5, page_down = 6, f5 = 15, f6 = 17, f7 = 18, f8 = 19, f9 = 20, f10 = 21, f11 = 23, f12 = 24 }
local FS = { f1 = "P", f2 = "Q", f3 = "R", f4 = "S" }
local MODS = { shift = 1, alt = 2, opt = 2, option = 2, ctrl = 4, control = 4 }

-- What a terminal sends for a key such as ctrl+c or shift+left. None and why, when there is no such key.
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
  local said = KEYS[low] or #key == 1 and key
  if not said then return nil, "unknown key " .. name end
  if low == "tab" and shift then said = "\27[Z" end
  if shift and #key == 1 then said = said:upper() end
  if ctrl then
    local code = said:upper():byte()
    said = said == " " and "\0" or #said == 1 and code >= 64 and code < 96 and string.char(code - 64)
    if not said then return nil, "ctrl goes with no such key: " .. name end
  end
  return alt and "\27" .. said or said
end
