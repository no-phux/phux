const plugin = require("@opencode/plugin")
const ui = require("@opencode/ui")

module.exports = plugin.defineWindow((ctx) => {
  const terminal = ctx.GetService("Terminal")
  const layout = ctx.GetService("Layout")
  const server = ctx.GetService("Server")
  const clients = new Map()
  const available = () => server.IsLocal() && terminal.Available()

  function close(id) {
    const client = clients.get(id)
    clients.delete(id)
    if (client) {
      client.exit.Disconnect()
      client.pty.Close()
    }
  }

  function attach({ sessionId, directory }) {
    if (!available() || clients.has(sessionId)) return
    const { executable = "phux", socket } = ctx.options
    if (typeof executable !== "string" || !executable.trim() ||
        (socket !== undefined && (typeof socket !== "string" || !socket.trim()))) {
      ctx.GetService("Toast").Error("Invalid Phux configuration", "Check the executable and socket options.")
      return
    }
    let pty
    try {
      pty = terminal.Create({
        directory, title: "Phux", command: executable,
        args: typeof socket === "string" ? ["--socket", socket, "attach"] : ["attach"],
      })
    } catch {
      ctx.GetService("Toast").Error("Could not start Phux", "Check the workspace directory and Phux executable.")
      return
    }
    const exit = pty.Exited.Once((code) => {
      if (clients.get(sessionId)?.pty !== pty) return
      clients.delete(sessionId)
      if (code) ctx.GetService("Toast").Error(`Phux exited with status ${code}`, "Check the Phux executable and socket.")
      panel.Refresh()
    })
    clients.set(sessionId, { pty, exit })
    panel.Refresh()
  }

  const panel = ctx.AddPanel({
    id: "terminal",
    title: "Phux",
    description: "Attach to the local Phux server",
    icon: "terminal",
    pane: "bottom",
    transient: true,
    enabled: available,
    onFocus(props) {
      if (!props.restored) attach(props)
    },
    onClose: ({ sessionId }) => close(sessionId),
    render(_view, props) {
      if (!available()) return ui.text("Phux requires a writable local terminal.")
      const client = clients.get(props.sessionId)
      if (!client) return ui.button({ text: "Attach to Phux", onPress: () => attach(props) })
      return ui.terminalSurface({
        key: client.pty.Id, session: client.pty, focused: props.active, w: "full", h: "full",
      })
    },
  })
  ctx.AddCommand({
    id: "toggle",
    title: "Phux: Toggle terminal",
    section: "terminal",
    slash: { name: "phux" },
    enabled: available,
    requiresSession: true,
    run() {
      if (available()) layout.TogglePanel("terminal")
    },
  })
  ctx.Disposing.Connect(() => {
    for (const id of clients.keys()) close(id)
  })
})
