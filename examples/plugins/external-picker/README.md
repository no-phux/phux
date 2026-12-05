# External picker

An independently installable Python **3.11+**, Linux/macOS package with file,
project-directory and HTTP(S) link variants. No dependencies beyond Python's
standard library. Actions use the normative `crates/phux-plugin/src/wire.rs`
`stdio-v1` messages, not subprocess phux calls or a socket.

```sh
phux plugin validate /absolute/path/external-picker
phux plugin install /absolute/path/external-picker
phux config reload
```

With a supporting client, use **Pick a file**, **Pick a project directory**, or
**Pick a session link** in the palette. The file action declares **Ctrl+Alt+F**;
a user binding wins over that default:

```toml
[keybindings.global]
"F8" = { action = "plugin-action", plugin = "com.phux.example.external-picker", id = "file" }
```

The action reads captured-session facts and sends stable IDs to a searchable
client-owned picker. Selection pastes one POSIX-shell-quoted literal to the
**original captured execution**, not later focus. There is no trailing newline,
no command execution, and no retry after unknown delivery. Quoting is for a POSIX
shell, not PowerShell, REPLs or arbitrary terminal programs. Cancellation completes
without a paste; refusals, stale targets, malformed replies and missing capabilities
stop visibly on stderr. Stdout is reserved for protocol frames.

## Current filesystem/link boundary

Until a captured-host `paths.read` adapter is committed, filesystem choices are a
shallow local scan (at most 1024 entries, 128 results, bounded frame budget) only
when the hello says the target was **observed**, uses **UDS**, has no satellite,
and has an absolute captured cwd. SSH, QUIC, WebSocket, satellite, headless and
missing-evidence targets refuse. A remote cwd is **never** opened locally. Projects
mean immediate subdirectories, not a heuristic repository crawler. Link choices
currently come from bounded captured pane **titles**, not terminal scrollback.

This is a temporary local-only surface, not remote-aware filesystem support.
The accepted cutover requires typed `ListPaths { query }` under `paths.read`,
routed on the captured pane host, plus typed `ReadScreen {}` under `panes.read` for
captured text links. Those effects are not in this checkout's producer contract;
this package does not guess their JSON result shapes or advertise them as shipped.

`PHUX_PLUGIN_STATE/preferences.json` retains opened/pasted counters outside the
replaceable package. A paste counter increments only after `kind = "pasted"` is
acknowledged. Counters are not proof a shell executed anything. The two small
`protocol.py`/`state.py` files are intentionally vendored in each standalone example,
not an installed SDK or a dependency on a sibling source directory.

## Manage and test

```sh
phux plugin update com.phux.example.external-picker
phux config reload
phux plugin log --failed
phux plugin disable com.phux.example.external-picker
python3 examples/plugins/qualify.py
```

Install copies the directory; link is the explicitly mutable development option.
Keep settings under the assigned state path. Exact restore/health surface status
and transport limits are in [plugins](../../../docs/plugins.md#portable-action-dialogue).
The qualification entrypoint also accepts explicit dev CLI/Rune binaries; see the
[sidecar instructions](../agent-sidecar/README.md#qualification).

Protocol tests copy the package outside source and simulate host replies. They
cover shell quoting, selection/cancel, both other variants, remote refusal,
unsupported/refused/stale replies and unknown paste delivery without retry. They
do **not** prove actual frontend admission or package-manager state injection.
All plugin commands are trusted user programs, not a sandbox.
