-- An event script, as Rex's `rex do` runs one and rexd keeps it running.
-- phux starts it with the server and restarts it when it fails. Its
-- `print` lines go to its log: `phux plugin log --startup journal`.

local seen = 0

local function note(what, session)
  seen = seen + 1
  print(string.format("#%d %s %s", seen, what, session or "?"))
end

rex.on("session_created", function(ctx, ev)
  note("session created", ev.session and ev.session.label or ctx.session_id)
end)

rex.on("session_destroyed", function(ctx)
  note("session closed", ctx.session_id)
end)

rex.on("terminal.bell", function(ctx)
  note("bell in", ctx.block_id)
end)

print("listening")
