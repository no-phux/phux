# Portable extensions in Rune

Rune's desktop adapter consumes `phux_plugin::catalog::CatalogSnapshot` and
`phux_plugin::session::ActionSession`. A package needs no Rune-specific Rust
branch. See [the platform contract](../../docs/extension-platform.md) and the
shared Rust wire types for the stdio-v1 dialogue's normative field names.

## Invoking and reloading

Actions appear in the palette. A manifest's portable `shortcut` supplies a
default; `[rune.keys]` takes precedence, including explicit `none` bindings:

```toml
[rune.keys]
"ctrl+alt+f" = "none"
"ctrl+alt+p" = "plugin:example.files/pick"
```

`plugin:<manifest-id>/<action-id>` names an exact plugin-qualified action.
For identifiers containing delimiters, use the JSON pair form
`plugin:["manifest-id","action-id"]`. Native modifier aliases and portable
shortcuts are canonicalized before collision/override checks.
`[rune] key-defaults = false` suppresses portable defaults as well as built-in
ones; explicit bindings still work. Effective maps belong to each window,
not a process-global `OnceLock`. Replacing a catalog removes old default keys
and palette rows together. Late palette commits and prompt callbacks cannot
act through a replacement generation.

The adapter checks the local configuration/manifests on a worker at most once
per second. Invalid replacement retains the previous working generation and
is visible in **Extension Diagnostics**, including rejected paths/reasons.
Disabled/removed packages retire their invocations when the generation installs.
Sidebar sections, text/exec widgets and link handlers use that same snapshot.
Confined `[ui]` scripts watch their files under the admitted native snapshot;
they retain their existing explicit trust/capability checks, not an independent
manifest identity registry.

The palette, tabs, tooltips and context menus show effective chords. Rune's
app-global macOS menu currently has no per-window accelerator provider, so it
shows command names **without** potentially false default key equivalents.
Keys-first dispatch still reaches the active window's effective map.

## Dialogue and ownership

Pickers use a native searchable editor and stable-ID rows; input uses a native
editor and Submit control. Enter submits; Escape, the close control and scrim
cancel. Every callback carries both invocation and request identity.

Workers transport bounded requests/replies. The window never awaits a child or
blocks for its stdio. While an invocation is active it schedules another frame
with Rune's `Tx::wake_after`; startup/catalog workers wake the window directly.
All admitted effects revalidate the originating runtime namespace, connection
epoch, invoking client, selected session, durable execution activation/instance,
arrangement placement and catalog generation. Missing evidence refuses; later
keyboard focus is never a substitute.

- Read returns bounded captured-session facts, with the captured pane first.
- Path search uses the ordinary captured host/cwd query and one central answer
  drain shared with the built-in path palette. Warming/failure is not empty
  success; result count, per-path bytes and total bytes are bounded.
- Screen reads use the original resource's committed publication, not a
  speculative per-view echo or the later focused pane.
- Focus selects an exact visible pane in this window, not server-global focus.
- Resize uses the ordinary captured arrangement operation and waits for its
  receipt before reporting success.
- Paste goes to the **original execution**, using `ControlPlane::apply_paste`
  (untrusted, acknowledged), not user-trusted clipboard paste. Queueing is not
  success. Refused and unknown delivery remain distinct; the adapter neither
  retries unknown input nor clears its delivery fence.
- Open names a manifest-declared pane, with split, tab, zoomed or overlay
  placement. An opaque handle belongs to this invocation only. Success waits
  for the owned presentation's execution/placement evidence and live view.
  Declared panes receive the exact private `PHUX_PLUGIN_INVOCATION` courier;
  the session remains pinned through worker reaping, late receipts and exact
  owned-view/unmount cleanup. Unresolved cleanup retains the courier and
  eventually refuses new invocations at the bounded retirement limit.
- Close addresses only an owned handle and never terminates an execution.
  Close of a stored placement waits for its ordinary layout receipt. Unknown
  mutations are not blindly retried or compensated by killing a process.
- Notify is informational/error text in this window.

Disconnect, session/client/activation/catalog replacement and cancellation retire
pending UI and channels. **Close Active Extension** retires a native pane/profile
presentation too. Completion and recent effect failures are bounded and visible
in **Extension Diagnostics**.

## Native shared health

**Extension Diagnostics** in the palette calls the shared
`phux_plugin::health::project_health` on the native owner thread. Refresh captures
an explicitly timestamped snapshot; all configured/retained rows have selectable
shared-model details. Projection capacity/encoding failures are shown, not hidden
by truncating rows. In-process catalog generation and actual registrations are
known here even when a newer desired generation was rejected or removed them.
“Active” means registered native launch/surface, **not** a running child or
application readiness. Unsupported kinds, widget variants, profile constraints,
contextual capability gaps and native worker failures remain explicit.

Confined UI uses the real build/lab tier and owned admitted script instances.
Per-package pending/denied/granted/stopped permission facts are shown alongside
its shared UI details; tier support is not permission approval. Old VM callbacks
and command rows cannot adopt another client incarnation or catalog generation.

Package provenance remains **Unknown** without an actual package-owner input.
Server activation remains **Unknown** because this runtime Client wrapper does
not expose authenticated local peer-PID evidence. Rune does not elevate readable
paths, saved PIDs or cached reports into health, nor borrow another connection.
A wholly unreadable replacement config is labeled as such; comparisons then use
only the last installed normalized source, not invented intent.

## Explicit limits and qualification

Declared pane packages are client-local. Rune refuses running that local package
path on a remote server or satellite; captured-route producer support is needed
before advertising that capability there. Native profiles compose declared panes;
profiles requiring agent/event activation name that shared-owner dependency
explicitly. External plugin-theme directories and terminal-specific widget kinds
without Rune adapters are diagnosed rather than advertised as working rows.

Stdio sessions start with `start_catalog_action_session_blocking` from the
captured catalog, not a re-opened configuration. Legacy captured-output actions
use the shared captured `LegacyAction` starter and pollable owned handle as well;
accepted replacement/disconnect/window close cancels that shared supervisor rather
than leaving an uninterruptible configuration-path worker.
The shared action source enum still lacks a Rune-key variant; keys currently use
the normative RunePalette source. This remains a producer/integration finding.

`desk::plugin_actions::session_tests` runs real external stdio children through
`Runtime<Desk>` key/pointer/editor/render paths. Its protocol clients are embedded
fixtures, **not** private-server multi-client acceptance. The
`native_extension_visual_review_frames` test writes picker/search/input GPU
and native shared-health frames through `test_support::snap` under
`RUNE_SNAP_DIR/extensions/`. Native
window/compositor behavior and integrated exact-HEAD server qualification remain
separate evidence; linkage and compilation do not establish platform parity.
