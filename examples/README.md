# Examples

Small, runnable programs that demonstrate one interface at a time. For the
basics, see [Drive a terminal from a script](../docs/scripting.md).

| Example | Shows |
| --- | --- |
| [Agents](./agents/README.md) | Waits, questions, fleet scheduling and pane-count reduction. |
| [Composition](./composition/README.md) | Sessions, snapshots, watches, event handlers and API discovery; [proofs](./composition/proofs.md) cover durable worktree launch, question relay and read-only review. |
| [Thermite](./thermite/README.md) | A host-local operations console generated from systemd services. |
| [Lua session picker](./lua/sessions.lua) | An action and key binding for `init.lua`. |
| [Theme plugin](./plugins/theme-pack/README.md) | A manifest and one theme, with no executable code. |
| [Agent board](./plugins/agent-board/README.md) | Desktop plugin UI: sidebar section, title-bar item, panel and palette command. |
| [External picker](./plugins/external-picker/README.md) | `stdio-v1` path and screen queries with pasted selection. |
| [Agent sidecar](./plugins/agent-sidecar/README.md) | `stdio-v1` session facts, owned overlay and supervised worker. |
| [Lua journal](./plugins/lua-journal/README.md) | A server-run Lua event script. |
| [Lua session count](./plugins/lua-sessions/phux-plugin.toml) and [agent bell](./plugins/lua-agent-bell/phux-plugin.toml) | A Lua exec widget and an event script with a grant. |
| [Network providers](./network/direct.py) | Direct and HTTP CONNECT WebSocket providers ([network plugins](../docs/network-plugins.md)). |

Maintained optional plugins live in [plugins](../plugins/README.md). Test-only
manifests live beside the tests that consume them.
