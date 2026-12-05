# Session agent sidecar

An independently installable Python **3.11+**, Linux/macOS package. No third-party
Python modules, build step, JS engine, or plugin-specific phux Rust branch.
Requires a client implementing the manifest's `stdio-v1` capabilities. Client
integration is qualified separately; installing the manifest is not proof that
an installed client can run it.

## Use

Copy this directory anywhere, review its commands, then:

```sh
phux plugin validate /absolute/path/agent-sidecar
phux plugin install /absolute/path/agent-sidecar
phux config reload
```

In a supporting desktop client, choose **Session agent context** from the palette
or use the manifest default **Ctrl+Alt+A**. To override it explicitly:

```toml
[keybindings.global]
"F7" = { action = "plugin-action", plugin = "com.phux.example.agent-sidecar", id = "context" }
```

The action reads at most 256 pane facts from the originally captured session,
opens its declared `context` overlay, and offers a searchable list of up to 64
panes. Select one to focus it **in this client only**. **Refresh captured session**
reads the same session again; **Set persistent agent filter** uses client input;
**Close context** or Escape ends the interaction. A stale, refused or unknown
reply is not retried. A user-cancelled picker explicitly closes only its owned
handle; on connection loss or protocol failure the host must retire that handle.
The action never discovers a socket, launches phux, or borrows another client.

The overlay displays plugin-wide preferences/counters, not session facts. This is
deliberate: `open_pane` names a fixed manifest command and has no per-invocation
payload. A shared “latest snapshot” file would show another simultaneous action's
session. Scoped facts therefore stay in the invoking client's picker, never in a
shared file. A richer session-specific pane needs a host-supplied, invocation-bound
presentation context; this package does not invent one.

## Persistent state and supervision

Action and pane state live under their assigned **`PHUX_PLUGIN_STATE`**, never in
the package. `preferences.json` retains the filter and acknowledged open/refresh/
focus counts across package replacement. Updates use a lock plus atomic rename and
fsync. Unknown preference versions fail without rewriting the data. These files
are preferences, not admission evidence; the client revalidates every effect.

`[[startup]] worker` demonstrates supervised lifecycle: it records start counts,
a timestamped heartbeat, and graceful stop in its **own assigned startup state**.
Legacy startup subdirectories can differ from action/pane state; the code never
infers their parent or silently merges the two. The worker deliberately does no
agent RPC. It is useful for observing supervision, not a claim of an agent backend.

**All these commands run as your user, not in a sandbox.** The supervised worker
inherits owner-level `PHUX_SOCKET` and could use it if changed. This example does
not open it. That inherited trust is not the scoped stdio action contract. Ordinary
manifest panes may also inherit terminal/socket authority; `display.py` uses only
its assigned preference files. Never treat example Python as a confinement layer.

```sh
phux plugin log --startup worker
phux plugin log --failed
phux plugin update com.phux.example.agent-sidecar
phux config reload
phux plugin disable com.phux.example.agent-sidecar
```

Disable must retire contributions, invocations and supervised processes; it must
not erase preferences. Config intent, a heartbeat file, and a live process are
separate observations. A retained `running` heartbeat alone does not prove health.
Exact lock restore and structured health commands depend on the installed CLI;
see [the live interface/status notes](../../../docs/plugins.md#portable-action-dialogue).
Do not substitute update/latest for exact restore.

## Qualification

```sh
python3 examples/plugins/qualify.py
python3 examples/plugins/qualify.py --mode basic --phux /abs/dev/phux --output /tmp/ext-basic-new
python3 examples/plugins/qualify.py --mode all --phux /abs/dev/phux --rune /abs/dev/phux-rune --output /tmp/ext-full-new
```

Run from the source checkout. The first command tests copied packages with a
simulated host, including cancellation, malformed/oversized frames, negative
results, preference retention, and owned-handle close. **It is not native/client
acceptance.** Basic mode actually validates, installs, lists, disables and enables
both copied packages through the supplied CLI. Full qualification starts only
private servers, drives two real TUI clients and Rune's realtime rendered tooling,
checks typed effect receipts and input destinations, and exercises package/state
lifecycle. Missing adapters fail, never skip or turn into fake-host passes.
Rune screenshots/element trees are rendered evidence, not native OS window evidence.
