# External picker

An independently installable Python **3.11+**, Linux/macOS package. File, project
and link actions use the committed `stdio-v1` wire interface. No dependencies,
local filesystem enumeration, nested phux commands or direct socket access.

```sh
phux plugin validate /absolute/path/external-picker
phux plugin install /absolute/path/external-picker
phux config reload
```

In a supporting client choose **Pick a file**, **Pick a project directory**, or
**Pick a session link**. The file default is **Ctrl+Alt+F**; user bindings win:

```toml
[keybindings.global]
"F8" = { action = "plugin-action", plugin = "com.phux.example.external-picker", id = "file" }
```

## Scoped reads, query and selection

File/project actions ask for a query with `client.input`, then request
`{"effect":"list_paths","query":"..."}` under **`paths.read`**. Only the
adapter supplies the original pane's host, cwd and route. A query never carries a
replacement target/cwd. Empty queries are permitted; refine broad queries rather
than assuming the first bounded result is a complete listing. **Refine query**
returns to input; Escape cancels. Query size is at most 1024 UTF-8 bytes, without
NUL. The last query prefix and invocation/acknowledged-paste counters persist in plugin state.

`kind = "paths"` carries at most 128 unique strings, 1024 bytes each / 8192 bytes
total, and explicit **`truncated`**. The project variant offers unique containing
directories of those host search hits. It does not stat them, infer Git roots, or
pretend the strings include directory/repository metadata. There is no local cwd
fallback, including for remote targets. Unsupported, warming or refused reads
stop with their exact reason; invoke again deliberately after resolving it.

Links request **`read_screen`** under `panes.read`: bounded text from the original
captured pane, not later focus or pane titles. A `screen` result contains at most
8192 UTF-8 bytes and `truncated`. A clipped final URL is omitted rather than guessed;
**Refresh captured screen** is an explicit user request for a new read, not a retry
after failure. Truncated path/screen results are labeled in the picker title.

Selection returns a stable ID. The action pastes the corresponding original
POSIX-shell-quoted literal to the **original captured execution**, with no added
newline and no execution claim. Labels replace control characters, but the selected
data is not silently changed. Quoting is not for PowerShell, REPLs or arbitrary
terminal programs. A multiline filename still requires ordinary untrusted-input
admission; refusal/cancellation is not success. Unknown delivery is never retried
or counted as pasted. Each typed delivery result is retained in a bounded journal
in plugin state; `unknown` counts uncertainty, never acknowledgement. Local-UDS
TUI sessions without the remote replay journal can return unknown even for small
file/link/project text, regardless of the target program's tty mode. Other clients
may acknowledge: trust the typed result, not a transport/tty guess. After unknown
the example still stops, does not retry, and does not report completion as success.
Wrong result kinds/correlation and oversized data fail without local/title fallback. Stdout is only protocol frames; stderr is diagnostics.

## State, lifecycle and qualification

Hello requires `state_path` / **`PHUX_PLUGIN_STATE`** and a separate unique
`invocation_path` / **`PHUX_PLUGIN_INVOCATION`**, without changing protocol version.
The picker does not use its ephemeral courier for settings. Durable preferences
and invocation/acknowledged-paste counters live outside replaceable code, with locked,
atomic fsynced publication. The small helpers are vendored in each independent
example, not an installed SDK or a sibling-source dependency.

```sh
phux plugin update com.phux.example.external-picker
phux config reload
phux plugin log --failed
phux plugin disable com.phux.example.external-picker
python3 examples/plugins/qualify.py
```

See [plugins](../../../docs/plugins.md#portable-action-dialogue) for exact restore,
health/activation distinctions and supported surface availability. A valid install
is not proof that a particular client supports the effects. Plugins run as your
user, **not in a sandbox**; this example deliberately uses only captured effects.

The default qualification tests copy packages outside source and simulate a host.
They test query/refine, clipping/truncation, remote scope delegation, bounds, typed
replies, cancellation, warming/refusal, multiline unknown-delivery and no retry.
They are not actual-client acceptance. The explicit-binary private-server driver
exercises real scoped reads, original-target input, panel couriers and two clients;
see [sidecar qualification](../agent-sidecar/README.md#qualification).
