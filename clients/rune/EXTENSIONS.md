# Portable extensions in the phux app

The desktop adapter consumes `phux_plugin::catalog::CatalogSnapshot` and
`phux_plugin::session::ActionSession`; packages need no Rune-specific Rust
branch. [Portable action dialogue](../../docs/plugin-dialogue.md) and the shared
Rust wire types define stdio-v1 field names.

## Invoking and reloading

Actions appear in the palette. A manifest's portable `shortcut` supplies a
default; `[rune.keys]` overrides it, including explicit `none`:

```toml
[rune.keys]
"ctrl+alt+f" = "none"
"ctrl+alt+p" = "plugin:example.files/pick"
```

`plugin:<manifest-id>/<action-id>` names an action; with delimiters use the
JSON pair `plugin:["manifest-id","action-id"]`. Native modifier aliases and
portable shortcuts are canonicalized before collision checks. `[rune]
key-defaults = false` suppresses portable and built-in defaults; explicit
bindings still work. Keymaps are per window, not a global `OnceLock`.
Replacing a catalog removes old default keys and palette rows together; late
palette commits and prompt callbacks cannot act through a replaced generation.

```text
config/manifests ──(worker, ≤ 1/s)──▶ CatalogSnapshot ──▶ palette, sidebar,
                                                        widgets, links, action session
                                invalid replacement ──▶ diagnostics; keep old generation
```

The worker checks local config/manifests at most once per second. Invalid
replacement keeps the previous generation and lists rejected paths/reasons in
**Extension Diagnostics**. Disabled/removed packages retire invocations when a
generation installs. Sidebar sections, text/exec widgets and link handlers use
the same snapshot. Confined `[ui]` scripts watch files under the admitted
native snapshot and keep their explicit trust/capability checks, not a
separate manifest-identity registry.

Palette, tabs, tooltips, context menus and the macOS menu bar show effective
chords. The menu bar takes each built-in command's first chord from the main
window's `[rune.keys]` and is updated on reload; `"none"` shows no key
equivalent. Plugin action chords stay out of the menu bar (plugins are
per-window); menu items are keys-first so a press reaches the effective map
before the menu.

## Dialogue and ownership

Pickers use a native searchable editor and stable-ID rows; input uses a native
multiline editor and Submit. Enter submits; Escape, close and scrim cancel.
Every callback carries invocation and request identity.

```text
window / Desk ──bounded request──▶ worker (catalog scan or stdio action)
      ▲                                  │
      └──── bounded reply; revalidate ───┘
       namespace · connection epoch · invoker · session ·
       execution activation/instance · placement · catalog generation
```

The window never awaits a child or blocks for stdio. Active invocations
schedule frames with Rune's `Tx::wake_after`; catalog/startup workers wake it
directly. Admitted effects revalidate namespace, connection epoch, invoking
client, session, durable execution activation/instance, arrangement placement
and catalog generation; missing evidence refuses and later keyboard focus is no
substitute. Browsing/native-view connections have no server attach client ID:
the private runtime identity and window namespace remain mandatory; the
optional wire ID is compared exactly.

| Operation | Contract |
| --- | --- |
| Read | Bounded captured-session facts, captured pane first. |
| Path search | Captured host/cwd query with one central drain shared with the built-in path palette. Warming/failure is not empty success; result count and per-path/total bytes are bounded. |
| Screen read | Original resource's committed publication, never a speculative per-view echo or later focused pane. A resize may advance that same stream's bootstrap; another stream or older bootstrap is refused. |
| Focus | Exact visible pane in this window, not server-global focus. |
| Resize | Current private projection of the captured group through native dividers' client-local geometry commit. Local reflow is immediate: no shared arrangement write, operation ID or receipt is invented. |
| Paste | Original execution via `ControlPlane::apply_paste` (untrusted, acknowledged), never user-trusted clipboard paste. Queueing is not success; refused/unknown stay distinct and unknown input is neither retried nor cleared. |
| Open | Manifest-declared pane (split, tab, zoomed, overlay); handle is invocation-only. Success needs owned execution/placement evidence and a live view. Before native creation an off-UI worker preserves the same-directory courier lease and original operation/scope evidence; the window revalidates private admission, then submits one native `ResourceCreate` without reconnect replay. Its immutable receipt gives durable key, server instance and activation; numeric lookup is never birth authority. |
| Close | Owned handle only. Invocation-owned execution retires through its immutable target after placement withdrawal; queued/committed stop is not proof of end. Completed/explicitly closed overlays keep ownership; user-adopted placement relinquishes termination authority even if later unmounted. Generic window shutdown does not kill ordinary durable/native-profile panes; unknown mutation is not retried. |
| Notify | Informational/error text in this window. |

Disconnect, session/client/activation/catalog replacement and cancellation
retire pending UI/channels. **Close Active Extension** also retires native
pane/profile presentation. Completion and recent effect failures are bounded
and shown in **Extension Diagnostics**. Window destruction transfers existing
captured owners to a bounded non-UI cleanup window. Exact cleanup and
action-worker completion release pins before receipt-fenced store resolution;
live-pin refusal retries cleanup only. Uncertain work stays in the shared
recoverable store, never an indefinite thread, leaked pointer, TTL deletion or
fabricated success. Diagnostics lists Rune-owned shared receipts and selectable
evidence as **Unknown** (not Running or native RPC permission); recovered file
evidence never replaces current exact native authority.

## Native shared health

**Extension Diagnostics** calls shared `phux_plugin::health::project_health` on
the native owner thread. Refresh captures a timestamped snapshot; every
configured/retained row has selectable shared-model details, and
capacity/encoding failures are shown rather than hidden by truncation.
In-process generation and actual registrations stay known even when a newer
desired generation was rejected/removed. “Active” means registered native
launch/surface, **not** a running child or app readiness. Unsupported kinds,
widget variants, profile constraints, contextual gaps and native worker
failures remain explicit.

Confined UI shows the real build/lab tier and admitted script instances: per
package pending/denied/granted/stopped facts beside shared UI details; tier
support is not permission approval. Old VM callbacks and command rows cannot
adopt another client incarnation or catalog generation.

Package provenance is **Unknown** without a package-owner input. Server
activation is **Unknown** because this Client wrapper has no authenticated
local peer-PID evidence. Paths, saved PIDs and cached reports never become
health, and another connection is never borrowed. A wholly unreadable
replacement config is labeled so; comparison uses only the last installed
normalized source.

## Explicit limits and qualification

Declared pane packages are client-local: the app refuses that local path on a
remote server/satellite until captured-route producer support exists. Native
profiles compose declared panes; profiles needing agent/event activation name
that dependency. External plugin-theme directories and terminal-only widget
kinds without Rune adapters are diagnosed, not advertised.

Stdio sessions start with `start_catalog_action_session_blocking` from the
captured catalog, not a reopened config. Legacy captured-output actions use
shared captured `LegacyAction` and its pollable owned handle; accepted
replacement/disconnect/window close cancels that supervisor instead of leaking
an uninterruptible config-path worker. The shared action source enum lacks a
Rune-key variant; keys use normative RunePalette. This remains a
producer/integration finding.

`desk::plugin_actions::session_tests` runs real external stdio children through
`Runtime<Desk>` key/pointer/editor/render paths; its protocol clients are
embedded fixtures, **not** private-server multi-client acceptance.
`native_extension_visual_review_frames` writes picker/search/input GPU and
native shared-health frames through `test_support::snap` under
`RUNE_SNAP_DIR/extensions/`. Native window/compositor behavior and exact-HEAD
server qualification remain separate evidence; linkage and compilation do not
establish platform parity.
