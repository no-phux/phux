-- From clients/rune/src/features/lua/tests.rs.
rex.action{ name = "greet", title = "Greet From Lua", run = function()
  local id, why = rex.ui.pick{ title = "Pick a greeting", items = {
    { id = "hi", title = "Hi", subtitle = "short" },
    { id = "hello", title = "Hello", detail = "longer" },
  } }
  rex.log("warn", "picked " .. tostring(id or why))
end }
rex.action{ name = "quiet", title = "Quiet Lua Action", run = function() end }
rex.bind("ctrl+alt+g", "greet")
rex.bind("ctrl+alt+i", function()
  local name, why = rex.ui.input{ title = "Your name", placeholder = "Ada" }
  rex.log("warn", "hello " .. tostring(name or why))
end)
rex.bind("ctrl+alt+s", "pane.split", { direction = "right" })
rex.bind("resize/h", "greet")
