---
group: internals
order: 0.65
---

# Extension platform materialization

Accepted implementation contract for **phux-adw3m**. This page describes the
complete destination, not proof that an unfinished implementation ships. The
existing resource architecture end-state epic is independent and remains intact.
Current user contracts are in plugins, clients, config, building and authority.

## Product contract

An external directory with `phux-plugin.toml` can provide a file/link/project
picker, a contextual agent sidecar, navigation, actions, panes, sidebar/status
contributions and themes. Installing, binding, invoking, reloading, updating,
restoring, diagnosing and disabling it require no per-plugin phux Rust changes.
CLI, TUI and Rune consume the same normalized declarations and report unsupported
presentation capabilities explicitly. They do not silently advertise dead rows.

External processes remain ordinary trusted user programs, not a sandbox. Rune's
confined `[ui]` scripts and the existing Rex-compatible Lua tier remain adapters,
not second package, identity, action or state authorities. Reuse their native
prompt/focus/layout operations; do not grow parallel admission policy. No new
network listener, general RPC proxy, server-global focus, emulator, or universal
orchestration framework is introduced.

## Portable extensions and client support

What each client presents today, moved from the user-facing
[Clients](./clients.md) page.

Packages are directories with `phux-plugin.toml`, not per-client registries. The
shared catalog normalizes plugin-qualified actions, panes, profiles, links,
sidebar sections, widgets, themes and agent declarations. A declaration being
configured or valid does not mean a client can present it. Legacy surface support
is listed in [plugins](./plugins.md#what-each-client-draws).

Opt-in [`stdio-v1` actions](./plugins.md#portable-action-dialogue) use private stdio
and a captured caller. The shared interface covers searchable pick/input,
captured-session facts/screen text, captured-host path search, client-local focus/
resize, declared invocation-owned panes, original-target paste and notifications.
Private invocation couriers carry bounded sanitized panel data without sharing
another caller's session; only that invocation's pane receives its courier path. A supporting adapter
advertises its actual capabilities in hello; a missing capability must be explicit,
never a dead row or a fallback to a different client's focus. Manifest `shortcut`
is a portable modifier chord; TUI `keys` is still a prefix-table sequence. Explicit
plugin-qualified user bindings override defaults.

**Availability:** qualify the exact CLI/TUI/Rune adapters, not merely a manifest
or shared crate. Headless effects require explicit unsupported/refused results;
`--target-json` is data, not a live client credential. Interactive CLI support,
where implemented, owns its own picker/input rather than borrowing a desktop.
Remote primaries unable to execute the installed local pane package must refuse
presentation, not assume shared filesystem paths. This is not a claim of browser,
phone, iOS or MCP presentation parity.
Rune's confined `[ui]` scripts remain a separate presentation tier, not a second
package/state/action authority. External processes remain trusted user programs.

The [picker](../examples/plugins/external-picker/README.md) and
[sidecar](../examples/plugins/agent-sidecar/README.md) can be copied and installed
outside this checkout. `just extension-examples` exercises copied packages with a
simulated host. The explicit-binary `--mode all` driver starts private servers and
two real TUI clients, plus Rune `--realtime --script --tree --snap`; it checks
acknowledged effects and input destinations while another client watches. Missing
adapters fail. Screenshots/element trees qualify rendered behavior, not a native
OS window or accessibility bridge. See [plugins](./plugins.md#portable-action-dialogue)
for install, bind, invoke, reload, update, restore availability, health and disable.

## Logical owners

- **Package store:** immutable installed revisions, source provenance, exact lock,
  recoverable publication and persistent plugin state outside package trees.
- **Catalog:** one validated, platform-filtered, plugin-qualified contribution
  snapshot with generation and diagnostics; preserve invalid configured rows.
- **Invocation:** a captured caller/route/target plus private client incarnation,
  bounded child dialogue, effects, replies, cancellation and result/logging.
- **Client adapter:** native rendering and execution of admitted effects against
  the exact captured caller; no worker thread borrows a live view or connection.
- **Activation:** replacement/retirement and observed process/contribution health,
  distinct from config intent, installed files, queued reload or successful exit.

These are cohesive modules, not a crate/thread/actor per noun.

## External action dialogue

Legacy `[[actions]]` commands keep their captured-output behavior. An action opts
into `protocol = "stdio-v1"` and declares its `capabilities` from the shared
catalog. Unknown protocols/capabilities fail validation. `shortcut` is an optional
portable modifier chord (`ctrl+alt+f`); existing `keys` keeps its TUI prefix meaning.
User bindings override plugin defaults. Explicit plugin-qualified action bindings
are reloadable in Rune as well as TUI. Palette, shortcut display and diagnostics
use the same effective catalog.

The shared runtime resolves the configured action once, scrubs ambient authority,
starts its argv in the package root and exchanges bounded JSON lines over its own
stdin/stdout. Stderr is diagnostics, never control. A host hello supplies version,
immutable captured context, actual supported capabilities and plugin state path.
Child requests have monotonically increasing numeric IDs and one typed effect;
correlated replies distinguish success, cancelled, unsupported, refused, stale,
unknown-delivery and protocol failure. No fabricated success or blind retry.

The shared Rust session interface, wire types and executable examples are the
normative field spelling. One pending effect, bounded queues/frames/output and an
explicit session deadline keep an extension from consuming unbounded memory or
holding the client indefinitely. Malformed/oversized/duplicate/unknown messages
fail closed, produce inspectable diagnostics and reap the child. Cancellation,
client disconnect/replacement, target replacement, disable/reload and shutdown
retire outstanding replies and invocation-owned UI. Late replies cannot revive
retired work. Process and descendant cleanup use only processes this invocation
started; no name/port-based killing.

### Effects

| Capability | Effect and owner |
| --- | --- |
| `client.pick` | Show a bounded searchable list on the invoking client; return selected stable item ID or cancellation. |
| `client.input` | Show a text input on that client; return text or cancellation. |
| `panes.read` | Return bounded pane/agent facts for the captured session; `ReadScreen` returns bounded text from the captured pane through ordinary observe admission, never later focus. |
| `paths.read` | `ListPaths { query }` searches only the captured pane's host and working-directory scope through ordinary authorized path search; return bounded paths and truncation evidence. Never enumerate a remote cwd on the invoking client's filesystem. |
| `panes.focus` | Select an exact visible pane of that captured session in this client only; preserve other clients' focus. |
| `panes.resize` | Resize in the captured client's arrangement through the ordinary layout operation. |
| `panes.open` | Open a manifest-declared pane in split/tab/zoomed/overlay placement against the captured anchor and return an invocation-owned opaque handle. |
| `panes.close` | Close only this invocation's owned presentation handle, not an arbitrary process/resource. |
| `panes.paste` | Deliver text only to the originally captured execution through existing untrusted/acknowledged input policy; preserve unknown-delivery fences. |
| `client.notify` | Show a bounded informational/error notice in this client. |

A supplied CLI target is data, never proof of a live client or authority. Headless
CLI/MCP give structured unsupported/refused results for client-only effects;
interactive CLI may render its own pick/input, never borrow another user's client.
A process may not provide a socket, client ID, replacement target or general method
to bypass the captured scope. Client adapters revalidate connection epoch, route,
resource/activation/instance and live placement immediately before applying effects.
Missing exact evidence refuses rather than falling back to later focus.

An invocation also owns a private ephemeral presentation directory, distinct from
persistent plugin state. The child receives `invocation_path` in hello and
`PHUX_PLUGIN_INVOCATION`; only its own declared pane receives the same path. This
lets a sidecar render and refresh captured session facts without sharing a
latest-session file across callers. The path/data conveys no authority. Keep the
directory pinned through invocation retirement and clean only that owned directory.
A client that cannot execute its local package on a remote primary server must
refuse that pane presentation explicitly, not assume shared filesystem paths.

The file/link picker proves captured-host path/screen read, pick and paste without
direct server access. A local-only fallback is not remote-aware acceptance. The
agent sidecar proves facts, an owned contextual pane, local focus, refresh and
retirement.
Neovim/navigation prove focus and resize semantics without server-global focus.

## Catalog and frontend adoption

Actions, panes, profiles, links, sidebar sections, widgets, themes and supported
agent declarations have one namespaced identity and deterministic platform/conflict
handling. TUI and Rune consume the shared snapshot, with frontend capability facts,
not independent manifest loaders. Every adapter either implements a contribution
or exposes a precise unsupported reason. Required portable actions, panes,
shortcuts and sidecar/status presentation work in both desktop clients.

An activation generation is installed as a whole. Removed keys/palette rows and
future pane launches disappear together; old invocation continuations cannot act
through a replacement catalog. Invalid replacement keeps the last working snapshot
and exposes the rejected generation. Rune's current script tier uses the same
plugin identity/state/action/catalog and retains its existing confined permissions.
No second registry is added for scripts.

## Package, state and restore

Installed code lives in immutable revision directories; a validated staged build
is promoted before its manifest becomes current. Running processes retain their
original package until retired. Linked developer packages are explicitly mutable.
Paths use collision-safe identities, not lossy sanitized IDs.

Every invocation/hook/startup/pane gets a consistent `PHUX_PLUGIN_STATE` outside the
package. User settings and persistent data never live in replaceable code. Startup
subdirectories remain compatible with existing per-sidecar state. Existing explicit
CONTINUUM/AGENT_TOOLS/bench overrides remain honored. Known bundled legacy state is
migrated without overwriting: copy to a new destination, preserve source, detect
conflicts, and make interrupted migration restartable. Unknown package-local state
is never silently deleted by update; retain or refuse with its exact path.

The existing plugin manager owns an evolved lock and restore command. Restore
selects the exact locked content identity or fails honestly, including unavailable
local/tar sources; it never fetches latest as a substitute. Update advances sources
deliberately and preserves build approval. Old v1 locks and manifest paths continue
to load and migrate safely; unknown future formats refuse without rewriting.
Serialize writers and use recoverable atomic publication for code/config/lock.
Bundled distro rewriting follows the same code/state separation.

## Activation and health

A shared report distinguishes configured, installed/linked, enabled, supported,
active, failed and restart-required facts, with generation, observation source and
reason. Missing/invalid manifests remain visible. Unreachable observers are unknown,
not healthy. Startup status distinguishes running, deliberately stopped, retrying,
gave-up and cap-skipped. `plugin list/inspect`, doctor and clients consume these
facts. Recent action/effect failures remain inspectable with bounded diagnostics.

Reload acknowledgment distinguishes requested/queued from actually reconciled.
Sidecars and event hooks reconcile on the running server through their existing
owners; if an entry truly cannot change live, report restart-required explicitly.
A preparation failure retains working activation. Disable retires contributions,
invocations and supervised processes, not persistent state or unrelated resources.

## Acceptance evidence

No item is complete from a document, schema, fake-only test or child report alone.

1. External picker and sidecar packages install from outside the source tree and
   execute by key and palette in real TUI and Rune paths; interactive/headless CLI
   behavior is explicit. No plugin-specific Rust branch.
2. Pick/input select and cancel; overlay opens/closes; focus/resize are local to the
   invoking client while another client watches the same session. Paste targets the
   original execution after focus changes and preserves unknown-delivery behavior.
3. Disconnect, activation replacement, malformed/oversized dialogue, child death,
   reload and disable reject stale effects and clean up only owned resources.
4. Install/update/restore, failing builds/publication, offline/missing sources,
   old locks, conflicting legacy state and bundled rewrite retain data and truthful
   observations. Re-enable does not duplicate supervised processes.
5. Shared catalogs, keys, runtime input rules, first-party Neovim/state plugins,
   schemas/generated references and supported frontend adapters pass affected gates.
6. Fresh independent correctness/security/contract review is dispositioned; parent
   reruns acceptance on integrated exact HEAD. Native and rendered behavior are
   distinguished from compilation. No release or production-server replacement.

## Implementation ownership

Multi-seam work uses exclusive worktrees: shared contract/runtime/catalog;
package/state/restore; activation/health; TUI adapter; Rune adapter; examples and
qualification/docs. Consumers start from committed producer interfaces. Parent is
integration-only after lane handoffs and owns final acceptance/publication. Beads
phux-adw3m records ready actions, lane leases, evidence and remaining requirements.
