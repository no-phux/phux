---
group: customize
order: 5.5
---

# Plugin action dialogue: stdio-v1 actions for phux plugins

A [plugin](./plugins.md) action that sets `protocol = "stdio-v1"` talks to the
client that ran it over JSON lines on its stdin and stdout.

`stdio-v1` provides shared session/catalog interfaces and standalone examples.
**Client availability is separate:** hello advertises actual adapter support.
A valid manifest, install, or simulated test does not prove an effect works in an
installed client. Qualify the exact CLI/TUI/Rune binaries; the legacy presentation
table in [What each client draws](./plugins.md#what-each-client-draws) is not a
stdio capability declaration.

An action opts in explicitly; omission keeps legacy captured stdout/stderr:

```toml
[[actions]]
id = "context"
title = "Session agent context"
contexts = ["pane"]
command = ["python3", "sidecar.py"]
protocol = "stdio-v1"
capabilities = ["panes.read", "client.pick", "client.input", "panes.focus", "panes.open", "panes.close"]
shortcut = "ctrl+alt+a"
```

`shortcut` is a modifier chord, distinct from TUI prefix `keys`. Unknown protocol
or capability names fail validation. User bindings take precedence. Explicit
plugin-qualified bindings avoid ambiguous action names:

```toml
[keybindings.global]
"F7" = { action = "plugin-action", plugin = "com.phux.example.agent-sidecar", id = "context" }
```

Supporting clients expose the same action in their palette and effective keys.
Do not invent a frontend-specific manifest, fallback socket, or arbitrary RPC
method when an effect is unsupported.

## Wire and scope

The host sends one JSON-line hello with `protocol = "stdio-v1"`, captured
`context`, supported `capabilities`, persistent `state_path` and ephemeral
`invocation_path`. These match `PHUX_PLUGIN_STATE` and `PHUX_PLUGIN_INVOCATION`;
the latter is unique to this invocation, pinned through owned-pane retirement.
The child emits one request at a time; IDs start at 1 and increase by exactly 1:

```json
{"type":"request","id":1,"effect":{"effect":"read_panes"}}
```

A correlated host reply has `type = "reply"`, `id`, and `result`. Successful
values are tagged with `kind`; other outcomes are explicit:

```json
{"type":"reply","id":1,"result":{"status":"unsupported","reason":"no captured client session"}}
```

Finish with `{"type":"complete","message":"Context closed"}` and exit zero.
Stdout is protocol; stderr is diagnostics, never control. Normative result shapes:
[`wire.rs`](../crates/phux-plugin/src/wire.rs); owned Rust channel API:
[`session.rs`](../crates/phux-plugin/src/session.rs). No Python SDK required.
Limits: 64 KiB frames, 256 rows/facts, 128 requests, 120-second deadline; adapters
may impose less. Malformed/oversized/duplicate frames and child death fail closed.
Path queries are at most 1024 UTF-8 bytes; results contain at most 128 unique paths,
1024 bytes each and 8192 bytes total. Screen text is at most 8192 bytes.
Both reads return explicit `truncated`; bounded results are not complete listings.

A child can atomically publish sanitized presentation data (at most 65536 bytes
per file) into its private invocation directory. Only its own admitted declared
pane receives that same courier path. Persistent preferences stay in plugin state;
never use a shared latest-session snapshot. Path/data conveys no authority. A
viewer must not recreate a retired directory. A remote primary unable to execute
the local installed package must refuse pane presentation, not assume shared paths.

| Capability | Typed effect | Scope |
| --- | --- | --- |
| `client.pick` | `pick` | Searchable bounded rows, returns stable item ID or cancellation. |
| `client.input` | `input` | Text input on the invoking client, or cancellation. |
| `panes.read` | `read_panes`, `read_screen` | Captured session facts or bounded text of the original pane, never later focus. |
| `paths.read` | `list_paths` | Search query on the captured pane's host/cwd/route; no replacement target or cwd. |
| `panes.focus` | `focus_pane` | Exact visible pane, this client's focus only. |
| `panes.resize` | `resize_pane` | Captured client's arrangement, ordinary layout resize. |
| `panes.open` | `open_pane` | This plugin's manifest-declared pane; returns an invocation-owned opaque handle. |
| `panes.close` | `close_pane` | Only that invocation's owned handle, not an arbitrary resource. |
| `panes.paste` | `paste` | Original captured execution through ordinary untrusted-input admission. |
| `client.notify` | `notify` | Bounded notice in the invoking client. |

A supplied `--target-json` is data, not observed authority. Headless CLI/MCP cannot
borrow another user's attached client. An interactive CLI may render its own
pick/input only when its adapter implements them; it cannot focus another client.
A connection epoch, route, target execution, layout and catalog generation are
revalidated immediately before effects. Disable, disconnect, replacement and
shutdown must retire outstanding replies and owned UI. Missing identity refuses;
there is no fallback to later focus. Ordinary manifests/processes are still
trusted programs, not a sandbox.

`cancelled`, `unsupported`, `refused`, `stale`, `unknown_delivery` and
`protocol_failure` are not success. Never fabricate a receipt or retry unknown
paste delivery: it may already have arrived.

## Standalone examples and qualification

- [External picker](../examples/plugins/external-picker/README.md): captured-host
  `list_paths` query/refine, containing project directories, captured-screen links,
  searchable selection, shell-quoted original-target paste and durable counters.
  Truncation is shown; warming/refusal stops visibly without retry. No local stat,
  remote-cwd enumeration, or title-only fallback.
- [Agent sidecar](../examples/plugins/agent-sidecar/README.md): scoped session
  facts, searchable local focus, persistent filter/counts and an owned contextual
  overlay. Refresh publishes bounded sanitized facts into that invocation's courier,
  never another caller's snapshot. The supervised worker records heartbeat/start/
  stop state without opening its inherited owner socket.

Both install as ordinary directories copied anywhere outside the source tree:

```sh
phux plugin validate /absolute/path/agent-sidecar
phux plugin install /absolute/path/agent-sidecar
phux config reload
# In a supporting client: palette → Session agent context; or Ctrl+Alt+A.
phux plugin update com.phux.example.agent-sidecar
phux config reload
phux plugin log --failed
phux plugin log --startup worker
phux plugin disable com.phux.example.agent-sidecar
```

`PHUX_PLUGIN_STATE` belongs to the plugin identity, not a replaceable code revision.
Keep preferences there; do not write settings beside the manifest. Existing
startup subdirectories may differ from action/pane state; use the provided path,
not inferred parents. Linked packages are explicitly mutable development sources.
`plugin restore --json`, in extension-platform builds, restores locked content;
it is not `update`/latest. Check your CLI's `plugin --help` for availability.
Configured `enabled`, installed files and exit zero are not observed activation
health. Inspect supported health reports, `plugin log`, startup logs and `doctor`
as separate observations; unreachable observers are unknown, not healthy.

```sh
just extension-examples
just extension-examples --mode basic --phux /abs/dev/phux --output /tmp/ext-basic-new
just extension-examples --mode all --phux /abs/dev/phux --rune /abs/dev/phux-rune --output /tmp/ext-full-new
```

Default: copied-package simulated-host tests. Basic: real CLI install/list/toggle.
Full: private profiles/sockets, real TUI PTYs and Rune
`--realtime --script --tree --snap`; typed reads/effects, contextual panel text,
input destinations and multiline refusal/cancel while another client watches.
Missing adapters fail. Rendered Rune evidence does not prove a native window or bridge.
The driver never replaces an installed phux, uses a live server, or kills by port/name.
