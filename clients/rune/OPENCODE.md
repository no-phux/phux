# OpenCode timeline

Tap a conversation by name in **Sessions** on phone or in the desktop sidebar.
To [start one](#starting-and-resuming-from-phux), choose **OpenCode** beside
**Session** on desktop or **Terminal** on phone. Only conversations reported by
the connected phux server are listed; archived OpenCode sessions are not
browsed. If the pane changes during a pending launch, the new conversation
stays in the list rather than taking focus.

Move the pointer to a desktop pane's top-right corner or Tab to the **Pane
view** switch; it stays there in both views and each split has its own switch.
Terminal is left, OpenCode right; the highlighted side is active. Switching
back keeps the draft, and on desktop each side keeps its view across focus
changes and resizes. A terminal with several conversations lets **Sessions**
choose one. When writable, **Send** and **Stop** go to OpenCode, not the
terminal. On phone Return adds a line and **Done** lowers the keyboard without
sending; finish marked text before sending. **Stopping…** awaits a reply. A
permission or question replaces the composer until answered; **Allow once**
and **Allow always** are separate.

See [Native OpenCode sessions](./OPENCODE_NATIVE.md) for milestones and
evidence.

The default `opencode-view` feature ships on desktop and phone, linking
`session-view`, `opencode-kit` and `opencode-pickers` from [OpenCode's desktop
workspace](https://github.com/anomalyco/opencode/tree/dev/packages/desktop)
(MIT) at the commit `Cargo.toml` pins. `Desk` implements session-view's
`TimelineHost` (`src/features/opencode/host.rs`); the timeline paints with a
`phux` theme from the window tokens, re-registered when their version moves
(`theme.rs`). With `[labs] opencode-timeline` on, an `AgentSession` with
provider `opencode` and a native id is addressable. Its pane draws no terminal
view, so typing/paste cannot reach a terminal. The composer and request docks
need an authorized endpoint; otherwise the view is read-only. Builds without
`opencode-view` use `off.rs` with neither timeline nor shortcut.

```sh
(cd clients/rune && env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --socket /tmp/phux-test/s)
just rune-snap /tmp/rune-frames opencode_   # gallery/opencode-*.png
```

### Opening a timeline

A single conversation and its terminal share a row; several conversations on
one terminal stay individually selectable. The desktop session switcher
resumes by conversation title or `OpenCode`; type `new opencode` to start one.
On phone, search `OpenCode` plus part of the title, even if renamed.

### Starting and resuming from Phux

A current Phux server can start its configured OpenCode integration. An older
server doesn't advertise the capability, so no launch control is shown.

- **Desktop:** ⌘K → **New OpenCode session**, or select an existing
  conversation. The row names host, session and folder.
- **Phone:** **Sessions** → **OpenCode**.

New uses the session on screen: its durable organization key and the absolute
folder of the shown terminal (else the shown conversation's parent terminal,
else the session's first local pane). There is no `$HOME` or local-folder
guess. The host returns the exact agent and parent in that session; the window
waits for the OpenCode id before opening it: 15 s to confirm the launch, then
30 s more (45 total) for the id. The status line names folder and session, then
shows *Checking OpenCode…*, *Starting OpenCode…*, unavailable, didn't start,
started but window moved on, or answer may be lost. On an unknown start,
**Check Sessions before trying again**; nothing retries automatically or types
into a terminal. Pressing New asks for a fresh separate launch; a timeout drops
only this window's local correlation, not host work.

`[labs] opencode-timeline` defaults on. Setting it `false` or **Settings → Labs
→ OpenCode timeline** hides conversations and launch controls; searching
`OpenCode` on phone points to that setting rather than changing it.

`[labs] opencode-auto-view` is off by default. Turn it on in **Settings → Labs
→ OpenCode auto view** to switch the terminal on screen to the native timeline
when OpenCode starts there. It requires `opencode-timeline`. Choosing
**Terminal** stays on the shell, and a background terminal never takes focus.

- **Existing TUI:** run it in a Phux pane with the
  [`@phux/opencode`](../../integrations/opencode-v2/README.md) companion
  enabled and open a conversation there. The companion reports the exact TUI
  session; the command name alone doesn't identify it. Keep using the shared
  host service for live access.
- **Start from Phux:** choose **OpenCode** in phone **Sessions** or desktop
  ⌘K; the host resolves its configured integration and current session folder.
  [ACP launch](../../docs/acp.md) and the CLI remain the route for an agent in
  a terminal pane. Either way the session becomes eligible once it reports its
  OpenCode session ID.

## Reaching OpenCode

```text
shown timeline pane ──AGENT_SESSION_ENDPOINT──▶ phux server
  ◀─ loopback URL + HTTP Basic password (memory only) ─┘
      │ local window: loopback URL directly
      │ remote window: forward through its phux connection (listed in palette)
      ▼
OpenCode server: reads messages, info, requests and events; writes only from
the pane in front
```

When a timeline pane is shown and the server advertises
`AGENT_SESSION_ENDPOINT`, the window asks once for that session
([Agent provider endpoints](../../docs/protocol-files.md#agent-provider-endpoints)).
A local window connects to the loopback URL; a remote window forwards the port
through its phux connection as a `localhost` link does. Panes naming the same
server share one connection. The window reads messages, info, open requests
and events, and writes only from the pane in front ([Writing](#writing)). It
never reads OpenCode's `service.json`. A prompt from elsewhere (phux's ACP
host, another client) arrives only as an inbox delivery, so the window rereads
that session's messages then.

The password stays memory-only in phux's redacting `EndpointSecret`, never in
logs, diagnostics, snapshots or settings. Leaving a pane revokes write access
and native input immediately while keeping up to four live same-source
connections warm for 30 s for a quick return; expired/deleted panes drop their
connection, and disconnect, lab toggle, forward stop, or a new phux connection
or machine drops every connection, credential and transcript. `opencode-kit`
keeps the Basic header in workers until they notice the drop and does not zero
it.

With no endpoint the pane says why in one or two plain sentences (`why.rs`)
and offers **Open the terminal**, or keeps a held transcript and replaces the
stream state with the reason. Retryable refusals — service not running
(`missing`, `stale`), no program (`no_process`), fixable file (`malformed`,
`untrusted`, `not_loopback`), lost connection, busy server, failed forward,
rejected password, unknown session — retry after 2, 4, 8 … up to 60 s. The
window wakes only for the next ask and only for shown panes. Others
(`no_endpoint`, `forward_disabled`, `not_shared_service`, permission denied,
older server, unreadable answer, satellite session, unknown sign-in scheme)
wait for the pane to be shown again or connection change. A down event stream
re-asks the server in case the service moved or stopped.

To try it, start the [isolated dev server](./DEVELOP.md) on the same socket.
The `opencode acp` process and its background service must run as the same
user with the same service state directory; qualification also uses
disposable service/state dirs. From the repository root:

```sh
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  target/debug/phux --socket /tmp/phux-test/s new --json -s work
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  target/debug/phux --socket /tmp/phux-test/s launch opencode --acp --session work
```

Open the agent session with the lab on.

## Writing

The keyboard-focus pane draws session-view's composer under the timeline and
writes on its read connection (`src/features/opencode/compose.rs`). Return on
desktop or **Send** on phone submits a prompt with a client message ID. The
line below says **Sending…** until OpenCode takes it, **Queued** behind a
running turn, and why on refusal (words return to the field). A send whose
answer never arrived says it may have arrived and is never resent
automatically. Stop or session-view's stop shortcut interrupts the run
(`resume=true`, matching OpenCode desktop). A failed write never stops the
pane; a 404 means the request was already settled elsewhere.

Composer focus, an open picker or a dock puts the window in
`Modal::FeatureField`: it owns typing, paste and IME, and window clipboard and
screenshot commands don't run over it. The pane has no terminal view, so
nothing typed reaches one.

An OpenCode request (permission or question-tool form) replaces the composer
with session-view's dock — a subagent's on its parent pane — and takes the
keyboard. Its answer goes through OpenCode; the dock closes when OpenCode
reports it settled anywhere. Allow once is a press or ⌘↩ (Ctrl+Return off
macOS), never plain Return, Space or a held key; Allow always is a separate
press; ⌘⌫ or **Deny** rejects. This holds for every permission, including
destructive and credential-bearing ones.

**The Inbox.** A session run by phux's ACP host also asks permissions over ACP
and waits on that answer; answering elsewhere doesn't withdraw it. While that
host has a question open, the dock's slot shows phux's own Inbox card with the
same draft/buttons, and the answer goes over ACP, settling both. While the ACP
turn runs, OpenCode's copy of a permission stays out of the dock: one request,
one route. OpenCode's question forms are never phux questions (OpenCode cancels
them for an ACP client that can't show forms), so they are answered only in the
dock. Sessions not run by phux's ACP host have no Inbox entry and use the dock
alone.

**Who may write.** The server grants the endpoint only to a caller with input
on the session terminal and on the server
([security](../../docs/security.md#agent-provider-endpoints)) — the access
that can already type into the agent. Without it (or while looking/stopped), a
window draws no composer/dock and writes nothing; its caption says read-only.

**Agent and model.** Controls above the phone conversation or in the desktop
composer toolbar choose agent, model and available effort for the next prompt;
`/agent` and `/model` open the same pickers (`compose/pick.rs`). They list the
session directory's providers, models, agents, configured model and slash
commands, read off the window thread (`live/catalog.rs`). An incomplete
catalog retries every 3 s up to five times; opening a picker rereads an
incomplete or 60 s-stale catalog at once. A pick stays with its session and
rides the next prompt, which switches before OpenCode takes it; once the server
reports the session running with it, the pick clears so OpenCode-side changes
show here. Provider connections stay in OpenCode.

**Files.** On desktop, a pasted image, pasted/dropped files, or **+** choose
files that join the prompt as session-view chips with remove buttons
(`compose/attach.rs`), read off the window thread. Images, PDFs and text files
go; limits are 10 files, 20 MB each, 30 MB total (OpenCode's limits); a model
declaring no image/PDF input takes none. Refusals say why under the field.
Files travel as `data:` URLs in the prompt request to the same OpenCode server
over the same loopback/forward; nothing else receives them and nothing is
written to disk. Once accepted the composer lets go (timeline shows OpenCode's
copy); a refused prompt gets files back.

**Media.** Prompt images draw as session-view thumbnails decoded off the
window thread; the frame holds their place until ready, and a press opens the
viewer. Other files show as name/type cards. Inline images decode directly;
`media:` references fetch through the active connection-scoped server,
cancelling immediately on connection drop.

The iOS bridge keeps an explicit `opencode-view` alias
(`ios/bridge/Cargo.toml`) and inherits the feature from `phux-rune`'s shipping
graph, so simulator/device builds link it and the phone watcher needs no
feature flag. The lab still controls access; a desktop preview capture or
static link is not proof of writable iPhone use.

To update OpenCode, pin all three crates to one `dev` commit, match every Rune
revision to `packages/desktop/Cargo.toml` there, refresh the lockfile and run
policy tests; `opencode_pins_our_rune` reports mismatches. `cargo xtask package`
builds the shipping graph including `opencode-view`; `PHUX_RUNE_FEATURES` adds
opt-ins like `plugin-ui`.

The feature also unifies `x11`, rune-kit's `markdown`, `math`, `mermaid` and
`syntax`, and serde_json's `preserve_order`. With preserve_order, JSON keeps
insertion order, so ordered output sets order explicitly (question forms sort
by field name); `just rune-check` tests `--all-features` to catch dependencies
on it.
