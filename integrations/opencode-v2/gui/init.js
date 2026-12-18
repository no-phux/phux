const plugin = require("@opencode/plugin")

module.exports = plugin.defineWindow((ctx) => {
  const terminal = ctx.GetService("Terminal")
  const server = ctx.GetService("Server")
  const sessions = ctx.GetService("Sessions")
  const available = () => server.IsLocal() && terminal.Available()
  const error = (detail) => ctx.GetService("Toast").Error("Could not open Phux", detail)

  ctx.AddCommand({
    id: "open",
    title: "Phux: Open terminal",
    description: "Create a terminal or enter /phux @7 to view an existing local terminal.",
    section: "terminal",
    slash: { name: "phux", arguments: true },
    enabled: available,
    requiresSession: true,
    async run(input) {
      const session = sessions.Routed()
      if (!available() || session?.serverId !== "local") return
      const target = (input || "").trim()
      // Match the CLI's nonzero u32 address before allocating a persistent tab.
      if (target && (!/^@[1-9][0-9]*$/.test(target) || Number(target.slice(1)) > 4294967295)) {
        return error("Expected a local address such as @7.")
      }
      const { executable = "phux", socket } = ctx.options
      if (typeof executable !== "string" || !executable.trim() ||
          (socket !== undefined && (typeof socket !== "string" || !socket.trim()))) {
        return error("Check the executable and socket options.")
      }
      const args = socket ? ["--socket", socket] : []
      if (target) args.push("native", "attach", target)
      else args.push("native", "create", "-s", "opencode", "-c", session.directory)
      try {
        const response = await server.RequestAsync("POST", `/api/experimental/session/${session.id}/terminal`, {
          command: executable, args, env: {}, cwd: session.directory, title: target ? `Phux ${target}` : "Phux",
        }, { server: "local", directory: session.directory })
        const id = response.json?.data?.id
        if (!response.ok || !id) return error("Check the workspace directory and Phux executable.")
        // The host owns the PTY and its lifetime. Never create a second shell to show it.
        if (available() && sessions.Routed()?.id === session.id) terminal.Select(session.id, id, true)
      } catch {
        error("Check the local OpenCode terminal service.")
      }
    },
  })
})
