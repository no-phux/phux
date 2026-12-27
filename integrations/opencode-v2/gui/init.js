const plugin = require("@opencode/plugin")

module.exports = plugin.defineWindow((ctx) => {
  const terminal = ctx.GetService("Terminal")
  const server = ctx.GetService("Server")
  const sessions = ctx.GetService("Sessions")
  const layout = ctx.GetService("Layout")
  const available = () => server.IsLocal() && terminal.Available()
  const error = (detail) => ctx.GetService("Toast").Error("Could not open Phux", detail)

  // Desktop adopts the new terminal on its next UI turn. Select alone
  // cannot reveal a hidden dock, and OpenAsync can spawn a second shell.
  function reveal(sessionId, id, remaining = 40) {
    if (!available() || sessions.Routed()?.id !== sessionId) return
    if (terminal.List(sessionId, []).some(tab => tab.id === id && !tab.hidden)) {
      layout.OpenPanel("terminal:main", { sessionId, instance: id })
      terminal.Select(sessionId, id, true)
      return
    }
    if (remaining === 0) return error("OpenCode didn't list the new tab. Check /terminal before retrying.")
    setTimeout(() => reveal(sessionId, id, remaining - 1), 50)
  }

  ctx.AddCommand({
    id: "open",
    title: "Phux: Open terminal",
    description: "Begin a session, or enter /phux NAME to come back to one.",
    section: "terminal",
    slash: { name: "phux", arguments: true },
    enabled: available,
    requiresSession: true,
    run(input) {
      const session = sessions.Routed()
      if (!available() || session?.serverId !== "local") return
      const target = (input || "").trim()
      // One word that is no option, before a persistent tab is made for it.
      if (target && !/^[^-\s]\S*$/.test(target)) {
        return error("Expected the name of a session, or an address such as @7.")
      }
      const { executable = "phux", socket } = ctx.options
      if (typeof executable !== "string" || !executable.trim() ||
          (socket !== undefined && (typeof socket !== "string" || !socket.trim()))) {
        return error("Check the executable and socket options.")
      }
      const args = socket ? ["--socket", socket] : []
      if (target) args.push("attach", target)
      else args.push("new", "-c", session.directory)
      try {
        const pty = terminal.Create({
          directory: session.directory, cwd: session.directory,
          command: executable, args, title: target ? `Phux ${target}` : "Phux",
        })
        reveal(session.id, pty.Id)
      } catch {
        error("Check the local OpenCode terminal service.")
      }
    },
  })
})
