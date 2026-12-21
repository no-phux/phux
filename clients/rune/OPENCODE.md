# OpenCode timeline

Tap a conversation by name in **Sessions** on phone or in the desktop
sidebar. To [start one](#starting-and-resuming-from-phux), choose **OpenCode**
beside **Session** on desktop or **Terminal** on phone. The app lists
conversations reported by the connected phux server; it doesn't browse
archived OpenCode sessions. If the pane changes while a launch is pending,
the new conversation stays in the list instead of taking focus.

Move the pointer to the top-right corner of the desktop pane or Tab
to the **Pane view** switch. It stays in that corner in both views.
Each split has its own switch. Terminal is on the left, OpenCode on the
right. The highlighted side is the view you're using.
Switching back leaves your draft in the conversation. On desktop, each
side of a split keeps its own view when you move focus or resize it.
When a terminal has several conversations, choose one in **Sessions**.
When the view is authorized to write, **Send** and **Stop** go to OpenCode,
not the terminal. On phone, Return adds a line, and **Done** lowers the
keyboard without sending. Finish choosing marked text before sending.
**Stopping…** means the interruption is awaiting a reply.
A permission or question takes the composer’s
place until it is answered; **Allow once** and **Allow always** are separate.

See
[Native OpenCode sessions](./OPENCODE_NATIVE.md) for the desktop and iOS
integration milestones and what proves each one.

The `opencode-view` Cargo feature ships on desktop and phone. It links
`session-view`, `opencode-kit` and `opencode-pickers` from
[OpenCode's desktop workspace](https://github.com/anomalyco/opencode/tree/dev/packages/desktop) (MIT) at the commit `Cargo.toml`
pins. `Desk` implements session-view's `TimelineHost`
(`src/features/opencode/host.rs`), and the timeline paints with a `phux` theme
registered from the window's tokens, again whenever their version moves
(`theme.rs`). With `[labs] opencode-timeline` on, an `AgentSession` whose
provider is `opencode` and that has a native id is addressable. Its pane is
drawn without a terminal view, so nothing typed or pasted reaches a
terminal from it. The composer and request docks require an authorized
endpoint; otherwise the view is read-only. Builds without
`opencode-view` use `off.rs` and have neither the shortcut nor the timeline.

```sh
(cd clients/rune && env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --socket /tmp/phux-test/s)
just rune-snap /tmp/rune-frames opencode_   # gallery/opencode-*.png
```

### Opening a timeline

A single conversation and its terminal share a row. When several
conversations share a terminal, each stays individually selectable.
In the desktop session switcher, type a conversation title or `OpenCode`
to resume work. Type `new opencode` to start a conversation instead.
On phone, search for `OpenCode` plus part of the title to narrow the list,
even if you renamed the conversation.

### Starting and resuming from Phux

A current Phux server can start the configured OpenCode integration on its
own host. An older server doesn't advertise that capability, so the app shows
no launch control rather than a button that cannot work.

- **Desktop:** press ⌘K and choose **New OpenCode session**, or select an
  existing conversation by name. The New row names the
  host, session, and folder it will use.
- **Phone:** open **Sessions** and press **OpenCode**.

New uses the session on screen: its durable organization key and the
absolute folder of the shown terminal (or the shown conversation's parent
terminal, else the session's first local pane). There is no `$HOME` or local
folder guess. The result is the exact agent and parent the host returns, in
that same session; the window waits for the conversation to publish its
OpenCode id before opening it. The host has 15 seconds to confirm the
launch. Once confirmed, the window waits up to 45 seconds total for the
id, including time spent starting the provider. A status line under the action names the
folder and session it will use, then says what is happening:
*Checking OpenCode…*, *Starting OpenCode…*, that OpenCode isn't available, that it
didn't start, that it started but the window moved on, or that the answer
may have been lost. **Check Sessions before trying again** when it says the
start is unknown; nothing is retried automatically, and no bytes are typed
into any terminal. Pressing New again after an unknown start asks the host
for a fresh, separate launch; it never resends the old one. A timeout drops
only this window's local correlation, not anything already running on the
host.

`[labs] opencode-timeline` defaults to on. Setting it explicitly to `false`
or turning it off in **Settings → Labs → OpenCode timeline** hides the
conversations and launch controls. Searching for `OpenCode` on phone then points you back to that
setting rather than changing it.

- **Existing OpenCode TUI:** Run it inside a Phux pane with the
  [`@phux/opencode`](../../integrations/opencode-v2/README.md) terminal
  companion enabled and open a conversation there. The companion reports
  the exact session the TUI is displaying; the command name alone does
  not identify a conversation. Keep using the shared service on the Phux
  host for live access to that session.
- **Start from Phux:** Choose **OpenCode** in **Sessions** on
  phone or from ⌘K on desktop; the connected host resolves its configured
  integration and the current session's folder. The [ACP
  launch](../../docs/acp.md) and CLI remain the route when you want the agent
  inside a terminal pane rather than the timeline. Either way the agent
  session becomes eligible when it reports its OpenCode session ID.

## Reaching OpenCode

A transcript comes from the OpenCode server behind the session, which the
phux server names (`src/features/opencode/live.rs`). When a timeline pane
is on screen and the server advertises `AGENT_SESSION_ENDPOINT`, the
window asks it once for that session
([Agent provider endpoints](../../docs/protocol-files.md#agent-provider-endpoints)).
The answer is a loopback URL on the server's machine and its HTTP Basic
password. A window on this machine connects to the URL. A window on
another machine forwards the port through its own phux connection, as a
`localhost` link does, and connects to the local end. That forward is
listed in the palette and stops with the connection. Panes whose answers
name the same server share one connection. The window reads messages,
session info, open requests and the event stream, and writes only from
the pane in front ([Writing](#writing)). It never reads
OpenCode's `service.json` itself. A prompt sent from elsewhere (phux's ACP
host, another client) reaches the stream only as an inbox delivery, so the
window reads that session's messages again when one is delivered.

The password stays in memory in phux's redacting `EndpointSecret`, never
in logs, diagnostics, snapshots or settings. Leaving a pane revokes its
write access and native input immediately while keeping up to four live
same-source connections warm for 30 seconds so returning to a conversation
does not cold-start or reconnect; expired or deleted panes drop their
connection, and a disconnect, lab toggle, forward stop, or new phux
connection or machine drops every connection, credential and transcript
immediately. opencode-kit keeps the Basic header in its workers until they
notice the connection dropped, and doesn't zero it.

When there is no endpoint, the pane says why in one or two plain
sentences (`why.rs`) and offers **Open the terminal**. If a transcript is
already held, the timeline stays and the reason replaces the stream state
above it. A service that isn't running yet (`missing`, `stale`), a pane
with no program (`no_process`), a file being fixed (`malformed`,
`untrusted`, `not_loopback`), a lost connection, a forward that failed, a
password OpenCode turned away, and a session the service doesn't have are
asked again after 2, 4, 8 ... up to 60 seconds. The window wakes only for
the next ask, and only for panes on screen. The rest (`no_endpoint`,
`forward_disabled`, `not_shared_service`, permission denied, an older
server, an answer it can't read, a satellite's session, an unknown sign-in
scheme) wait until the pane is shown again or the connection changes. An
event stream that stays down asks the server again, in case the service
moved or stopped.

To try it, start the [isolated Phux dev server](./DEVELOP.md) on the same
socket as the client above. The `opencode acp` process and its OpenCode
background service must run as the same user and use the same service
state directory. For qualification, use a disposable OpenCode service
and state directory as well. From the repository root:

```sh
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  target/debug/phux --socket /tmp/phux-test/s new --json -s work
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  target/debug/phux --socket /tmp/phux-test/s launch opencode --acp --session work
```

Open the agent session with the lab on.

## Writing

The pane in front (the one with the keyboard) draws session-view's own
composer under the timeline, and writes on the connection it reads from
(`src/features/opencode/compose.rs`). Return on desktop or **Send** on phone
submits the prompt through OpenCode's API with a message ID of its own.
The line under the field says
**Sending…** until OpenCode takes it, **Queued** while it waits behind the
running turn, and why when OpenCode turns it away; the words then come
back into the field. A send whose answer never came says it may have
arrived and is never sent again by itself. Stop, or session-view's stop
shortcut while a turn runs, interrupts the run (`resume=true`, as
OpenCode's desktop app does). A write that fails never stops the pane,
and a 404 on one means the request was already settled elsewhere.

While the composer has focus, a picker is open, or a dock stands in its
place, the window is in `Modal::FeatureField`: like the find field, it
owns typing, paste and IME, and the window's clipboard and screenshot
commands don't run over it. The pane has no terminal view, so nothing
typed reaches one.

A request OpenCode raises (a permission, or its question tool's form)
replaces the composer with session-view's dock, a subagent's on its
parent's pane, and the dock takes the keyboard. Its answer goes back
through OpenCode, and the dock closes when OpenCode says the request was
settled, here or anywhere else. Allow is a press or ⌘↩ (Ctrl+Return off
macOS), never a plain Return, Space or a held key, as phux's held actions
are decided; ⌘⌫ or **Deny** rejects. This holds for every permission,
which covers the destructive and credential-bearing ones.

**The Inbox.** A session phux's ACP host runs asks its permissions over
ACP too, and the host waits on that answer; it doesn't withdraw its
question when the request is answered another way. So while that host has
a question open, the dock's place shows phux's own question, the Inbox's
card with the same draft and buttons, and the answer goes over ACP, which
settles both. While its turn runs, OpenCode's copy of a permission stays
out of the dock. Each request is decided in one place, by one route.
OpenCode's question forms are never phux questions (OpenCode cancels them
for an ACP client that can't show forms), so they are answered only in the
dock. Sessions phux's ACP host doesn't run have no Inbox entry and use the
dock alone.

**Who may write.** The phux server hands out the endpoint only to a caller
with input on the session's terminal and on the server
([security](../../docs/security.md#agent-provider-endpoints)), the access
that already types into the agent. A window without it, or a pane still
looking or stopped, draws no composer and no dock and writes nothing; its
caption says read-only.

**Agent and model.** Use the controls above the conversation on phone
or in the composer toolbar on desktop. Choose the agent, model and, when
available, effort for the next prompt. `/agent` and `/model` open the
same pickers (`compose/pick.rs`). They list what that server offers
for the session's directory: its providers, models, agents and
configured model, read once per server and directory off the window's
thread (`live/catalog.rs`). A read that comes back without models or
agents (a server that has only just started lists none yet) is read
again a few seconds later, up to five times, and whenever a picker
opens. A pick holds for its session and rides on the next prompt, which
switches the session before OpenCode takes it; once the server says the
session runs with it, the pick goes, so a change made in OpenCode itself
shows here. Connecting providers stays in OpenCode.

**Files.** An image pasted from the clipboard, files pasted or dropped on
the pane, and files chosen with **+** join the prompt as session-view's
chips, each with its remove button (`compose/attach.rs`). A file is read
off the window's thread. Images, PDFs and text files go; a prompt carries
up to 10 files, each up to 20 MB (OpenCode's own limit) and 30 MB
together; and a model whose server says it reads no images or PDFs takes
none. A file that can't go says why under the field. The files travel
inside the prompt's own request, as `data:` URLs, to the OpenCode server
the pane already writes to, over the same loopback connection or forward
as everything else. Nothing else receives them, and nothing is written
to disk. The composer lets go of them once OpenCode takes the prompt
(the timeline then shows OpenCode's copy), and a prompt OpenCode turns
away gets its files back.

**Media.** A prompt's images draw in the timeline as session-view's
thumbnails, decoded off the window's thread: the frame holds the image's
place until it is ready, and a press opens the viewer. Any other file
shows as a card with its name and type. Inline images decode directly, and
`media:` references are fetched through the active, connection-scoped
OpenCode server (cancelled immediately when the connection drops).

The iOS bridge keeps an explicit `opencode-view` alias
(`ios/bridge/Cargo.toml`) and inherits the feature from `phux-rune`'s shipping
graph, so ordinary simulator and device builds link it and the phone watcher
needs no feature flag. The lab still controls access. A desktop phone-preview
capture or a successful static link is not proof of the writable iPhone
workflow.

To update OpenCode, pin all three crates to the same commit from `dev`.
Match every Rune revision to `packages/desktop/Cargo.toml` at that commit,
refresh the lockfile and run the policy tests. `opencode_pins_our_rune`
reports both revisions if they differ.
`cargo xtask package` builds the shipping graph, which includes
`opencode-view`; `PHUX_RUNE_FEATURES` adds opt-in features such as
`plugin-ui`.

The feature also unifies features into shared dependencies: rune's
`x11`, rune-kit's `markdown`, `math`, `mermaid` and `syntax`, and
serde_json's `preserve_order`. With that last one a JSON object keeps
its own key order, so code that shows or writes one in order picks the
order explicitly (question forms sort by field name). `just rune-check`
tests with `--all-features` and catches a case that depends on it.
