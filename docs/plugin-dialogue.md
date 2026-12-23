---
group: customize
order: 5.5
---

# Plugin action dialogue

A `stdio-v1` action exchanges JSON lines with the invoking client over stdin and stdout.

Declare the capabilities you need in the [manifest](./plugins.md#manifest-fields).
Check the host's hello for the ones this client supports.

Actions opt in explicitly; omission keeps legacy captured stdout/stderr:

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

`shortcut` is a portable modifier chord (`ctrl`, `alt`, `shift`, `super`),
distinct from the TUI prefix `keys`. Unknown protocols or capability names
fail validation. User bindings win over plugin defaults; qualify a binding
when action names may collide:

```toml
[keybindings.global]
"F7" = { action = "plugin-action", plugin = "com.phux.example.agent-sidecar", id = "context" }
```

Supporting clients expose the action in their palette and effective keys. Do
not invent a frontend-specific manifest, fallback socket, or arbitrary RPC
method for an unsupported effect.

## Wire and scope

The host sends one hello with `protocol = "stdio-v1"`, captured `context`,
supported `capabilities`, persistent `state_path` and ephemeral
`invocation_path`. `state_path` matches `PHUX_PLUGIN_STATE` and
`invocation_path` matches `PHUX_PLUGIN_INVOCATION`; the latter is unique to
this invocation and pinned through owned-pane retirement. The child emits one
request at a time; IDs start at 1 and increase by exactly 1:

```json
{"type":"request","id":1,"effect":{"effect":"read_panes"}}
```

A correlated host reply has `type = "reply"`, `id`, and `result`. Successful
values are tagged with `kind`; other outcomes are explicit:

```json
{"type":"reply","id":1,"result":{"status":"unsupported","reason":"no captured client session"}}
```

Finish with `{"type":"complete","message":"Context closed"}` and exit zero.
Stdout is protocol; stderr is diagnostics, never control. Normative result
shapes are in [`wire.rs`](../crates/phux-plugin/src/wire.rs); the owned Rust
channel API is in [`session.rs`](../crates/phux-plugin/src/session.rs).
Limits: 64 KiB frames, 1 MiB total child stdout, 256 rows/facts, 128 requests,
and a 120-second deadline; adapters may impose less. Malformed, oversized or
duplicate frames and child death fail closed. Path queries are at most 1024
UTF-8 bytes; path results contain at most 128 unique paths, 1024 bytes each
and 8192 bytes total. Screen text is at most 8192 bytes. `list_paths` and
`read_screen` results return explicit `truncated`; bounded results are not
complete listings.

A child can atomically publish sanitized presentation data (at most 65,536
bytes per file) into its private invocation directory. Only its own admitted
declared pane receives that same courier path. Persistent preferences stay in
plugin state, never a shared latest-session snapshot. Paths and data convey no
authority: a viewer must not recreate a retired directory, and a remote primary
unable to execute the local installed package must refuse pane presentation
rather than assume shared paths.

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

A supplied `--target-json` is data, not observed authority. Headless CLI and
MCP cannot borrow another user's attached client. An interactive CLI may
render its own pick/input only when its adapter implements them; it cannot
focus another client. A connection epoch, route, target execution, layout and
catalog generation are revalidated immediately before effects. Disable,
disconnect, replacement and shutdown retire outstanding replies and owned UI.
Missing identity refuses; there is no fallback to later focus. Manifests and
processes are still trusted programs, not a sandbox.

`cancelled`, `unsupported`, `refused`, `stale`, `unknown_delivery` and
`protocol_failure` are not success. Never fabricate a receipt or retry unknown
paste delivery: it may already have arrived.

<a id="standalone-examples-and-qualification"></a>

## Standalone examples

- [External picker](../examples/plugins/external-picker/README.md): host-scoped
  path and screen queries, searchable selection, quoted paste to the original
  target, visible truncation, and durable counters.
- [Agent sidecar](../examples/plugins/agent-sidecar/README.md): captured
  session facts, searchable local focus, durable preferences, and an
  invocation-scoped overlay. Its supervised worker records lifecycle state
  without opening the inherited owner socket.

Both install from an ordinary directory copied outside the source tree:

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

`PHUX_PLUGIN_STATE` belongs to the plugin identity, not a replaceable code
revision. Keep preferences there; do not write settings beside the manifest.
Existing startup state subdirectories may differ from action/pane state; use
the provided path, not inferred parents. Linked packages are explicitly
mutable development sources. `plugin restore --json` restores locked content,
not the latest revision; check `phux plugin --help` for availability.
Configured `enabled`, installed files and exit zero are not observed activation
health: inspect supported health reports, `plugin log`, startup logs and
`doctor` as separate observations; unreachable observers are unknown, not
healthy.
