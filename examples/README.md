# Examples

Small, runnable programs that demonstrate one interface at a time:

- [Thermite bare-metal console](./thermite/README.md): generate a host-local
  phux workspace from the systemd services placed on each machine.
- [Drive a terminal from a script](../docs/scripting.md) and try the
  [agent examples](./agents/README.md) for waits, status, and questions.
- [A theme plugin](./plugins/theme-pack/README.md): a manifest and one theme,
  with no executable code.
- [An agent board](./plugins/agent-board/README.md): a plugin that draws in
  the desktop app's window, with a sidebar section, a title bar count, a palette
  command and an action.

Maintained optional plugins live in [plugins](../plugins/README.md). Test-only
manifests live beside the tests that consume them.
