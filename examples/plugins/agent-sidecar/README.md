# Session agent sidecar

An independently installable Python **3.11+**, Linux/macOS package. No dependencies,
build step, JS engine, SDK framework or plugin-specific phux Rust branch. Requires
a client implementing the declared `stdio-v1` effects and invocation courier.
Installing a manifest does not prove an installed client can present it.

## Use

Copy this directory anywhere, review the commands, then:

```sh
phux plugin validate /absolute/path/agent-sidecar
phux plugin install /absolute/path/agent-sidecar
phux config reload
```

Choose **Session agent context** in a supporting desktop palette or use the default
**Ctrl+Alt+A**. To override it explicitly:

```toml
[keybindings.global]
"F7" = { action = "plugin-action", plugin = "com.phux.example.agent-sidecar", id = "context" }
```

The action reads at most 256 pane facts from the originally captured session,
publishes a bounded sanitized snapshot, opens its declared `context` overlay, and
offers a searchable list of up to 64 panes. Selecting a pane focuses it **only in
this client**. **Refresh captured session** re-reads the same captured session and
atomically replaces the panel snapshot. **Set persistent agent filter** uses client
input. **Close context** or Escape ends the interaction and closes only the owned
handle. A stale/refused/protocol/unknown result stops without retry; host retirement
must then clean owned UI. The action never opens a socket or launches phux.

## Invocation-bound contextual panel

Hello includes **`invocation_path`**, matching **`PHUX_PLUGIN_INVOCATION`**, separate
from persistent state. The host creates a unique private ephemeral directory for
each simultaneous invocation and pins it through session and owned-pane retirement.
Only this invocation's admitted declared pane receives the same courier path.
The pane template is for action-owned launch; opening it alone without a courier
refuses with an explicit instruction to invoke **Session agent context**.
Remote primaries unable to execute the installed local package must refuse pane
presentation explicitly; there is no guessed shared filesystem or remote socket.

`presentation.py` writes `context.json` atomically inside that exact existing
directory: a sanitized session/host/captured-pane header and at most 64 bounded
agent/pane rows. Files stay below **32768 bytes**, smaller than the wire contract's
65536-byte presentation recommendation; omitted rows are explicitly labeled. No
private admission token is serialized, and data/path conveys no authority.

`display.py` renders **those invocation-specific facts**, not a plugin-wide latest
snapshot. It refreshes when the action publishes a new read. It exits cleanly when
its courier disappears and never recreates the directory. Preferences/counters
appear separately as plugin-wide state. Simultaneous same-plugin actions cannot
show each other's context file. The snapshot is observed data, not live authority;
every mutation still requires fresh host admission on the captured session.

## Durable state and supervised worker trust

Action/pane **`PHUX_PLUGIN_STATE`** is outside replaceable code. `preferences.json`
retains filter and acknowledged open/refresh/focus/close counts across package
replacement. Writes use a lock, atomic rename and fsync; unknown preference versions
refuse without rewriting. Do not put persistent settings in the ephemeral courier.

`[[startup]] worker` records start counts, a timestamped heartbeat and graceful stop
in its **own assigned startup state directory**. Legacy startup subdirectories can
differ from action/pane state; the code does not infer parents or merge them. The
worker demonstrates supervision, not an agent RPC backend.

**All commands run as your user, not in a sandbox.** The worker inherits owner-level
`PHUX_SOCKET` and could use it if changed; this example does not. That trust is not
the scoped stdio action contract. Ordinary declared panes may also inherit terminal/
socket authority; this viewer uses only its assigned courier and preferences.

```sh
phux plugin log --startup worker
phux plugin log --failed
phux plugin update com.phux.example.agent-sidecar
phux config reload
phux plugin disable com.phux.example.agent-sidecar
```

Disable retires contributions, invocations and supervised processes, not preferences.
A retained heartbeat file alone is not health. Config intent, installed files,
observed activation and process liveness remain separate facts. Exact lock restore
and health availability are described in [plugins](../../../docs/plugins.md#portable-action-dialogue);
never substitute update/latest for restore.

## Qualification

```sh
python3 examples/plugins/qualify.py
python3 examples/plugins/qualify.py --mode basic --phux /abs/dev/phux --output /tmp/ext-basic-new
python3 examples/plugins/qualify.py --mode all --phux /abs/dev/phux --rune /abs/dev/phux-rune --output /tmp/ext-full-new
```

Default tests copy packages outside source and simulate host replies. They cover
negative/typed framing, durable concurrent preferences, two simultaneous same-plugin
couriers, actual viewer text/context, independent refresh/retirement, sanitization
and file bounds. **They are not frontend/native acceptance.**

The explicit-binary driver uses only private profiles/servers. It exercises
captured-host paths and original-pane screen reads after local focus changes,
query/refine, owned contextual panel text read through real terminal snapshots,
original-target paste receipts, watcher focus isolation and multiline input
refusal/cancellation. Stale generation, child failure and lifecycle checks remain
strict. Missing adapters fail, not skip. Rune `--realtime --script --tree --snap`
provides rendered evidence, **not native OS window or accessibility-bridge proof**.
Parent integration runs that driver against the actual adapter binaries.
