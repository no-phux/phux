rex.action{
  name = "phux_chat",
  title = "Open phux Chat",
  args = { chat = "string", agent = "string?" },
  run = function(_, args)
    local window, err = rex.session.new_window{
      window_label = "phux chat: " .. args.chat,
      layout = rex.layout.block{
        flavor = "com.superlogical.terminal.shell",
        options = {
          command = { "phux", "chat", "run", args.chat, "--", args.agent or "codex" },
        },
      },
    }
    if err ~= nil then error(err, 0) end
    return window
  end,
}
