---
group: build
order: 6
---

# Resource kinds beyond terminals

Run headless processes and publish trees, frames and typed documents.

[Methods and grants](./reference/kinds.md)

## Headless processes

A phux 2.0 server does not run these yet.

`Process` runs a program in a session without a terminal, PTY, or pane.
`phux server --no-seed` skips the initial shell; for no restored sessions use
a separate socket and clean state. On the same local owner socket:

```sh
phux new --empty --json -s jobs
session=$(phux ls --json | jq -r '.sessions[] | select(.name == "jobs") | .key')
op=$(openssl rand -hex 16)
phux process create --session "$session" --operation "$op" --cwd / \
  -- /bin/true > created.json
phux resource execution --request-json \
  "$(jq -c '{execution:.execution_ref,timeout_secs:10}' created.json)"
```

Use absolute paths for program and cwd. The server runs argv directly with no
inherited environment and all three standard streams on `/dev/null`; save
output to a file. The program has the server user's filesystem and network
access with no sandbox. Creation and lookup require the local owner connection
without delegation.

Success from `create` means the launch request was recorded. Inspect the
[exact execution result](./scripting.md#exact-execution-results) for the
outcome. After a lost reply, look up the original request:

```sh
phux process operation --session "$session" --operation "$op"
phux resource list --session "$session"
```

`process create` and `process operation` print JSON with `authority`,
`session`, `resource`, `idempotency_key`, `execution_ref` (null if activation
unavailable), and `replayed`. `process stop` returns `accepted: true`, the
stop `idempotency_key`, and supplied `execution_ref`. These receipts omit
`schema_version`. `resource list` includes durable members without live pane
handles; `ls` counts them in membership but omits them from its live pane list.

To force-stop a running process, use its exact execution reference and a fresh
operation ID (confirm at prompt or `--yes`); keep that ID to repeat the stop:

```sh
stop=$(openssl rand -hex 16)
phux process stop --yes --operation "$stop" \
  --execution-json "$(jq -c .execution_ref created.json)"
```

Acceptance records the request; read `resource execution` to confirm exit. The
server signals the child's process group; descendants that leave it can
survive. Killing the session requests a graceful stop before forced stop.

Lookup never launches a program. Operation records are retained up to 24 hours
or 10,000 newer operations; after eviction, reusing an ID can run again.
Reconcile unknown outcomes before retrying. A crash can leave a surviving
process or unobserved exit. Active processes block live upgrades. A cold start
does not rerun a saved process.

### Execution observations

`resource execution` takes an `execution` object: full `authority`/`resource`
keys, positive `activation`, nonzero 32-hex `instance`. Only `timeout_secs`
(1–3600) may accompany it; omit for one read. Invalid input exits 2 with
`error.code: "invalid_argument"` on stderr.

The nullable `observation` repeats `activation` and `instance` and adds:

| Field | Values |
| --- | --- |
| `state` | `starting`, `running`, `stopping`, `completed`, `failed`, `lost`, `abandoned`, `unknown` |
| `outcome` | Null or `type`: `exited` + `code`, `signaled` + `signal`, `unobserved` (neither); handle unknown types |
| `diagnostic` | Null or `stage` + nullable `errno`; only `pty`, `spawn`, `cwd`, `exec` prove failure before the program ran; `handshake`/`engine` leave it uncertain |
| `persistence_pending` | While true, state is last committed; waits continue even if it looks final |

A `lost` execution may still run; check the [result status](./scripting.md#exact-execution-results).

## Document resources

Besides `Terminal` and `AgentSession`, the host carries three whole-document
kinds: `AccessibilityTree` (JSON tree), `PixelSurface` (window/display/page
frames, PNG or JPEG), and `Document` (one content type fixed at open,
[typed documents](#typed-documents)). Each is a pane child, survives restore
and reconnect, and is named for what it observes (`--app Safari`, `display`, a
page title) or by `--name`. Clients draw by type: images as images, JSON
pretty-printed, Markdown through the [Markdown
viewer](./desktop-settings.md#markdown-viewer), other text as source (HTML not
rendered). A client attaches only kinds its `HELLO` lists, so a document-only
client needs no Terminal codec.

```text
producer publish (≤4 MiB) ─▶ server slot (newest wins) ─▶ RESOURCE_OUTPUT
      ▲                                                     │
      └── input intent (if controlled) ◀── viewer intent ◀── client
```

Streams are read-only; typing/paste/resize go to the producer as typed intents
([producers](#producers)). Closing a placement leaves the producer and other
viewers running. Prefer meaning over pixels (app integration, then tree, then
pixels). MCP tools: `phux_documents`, `phux_tree_snapshot`/`phux_tree_wait`,
`phux_surface_snapshot`, `phux_document_*` ([parity](./reference/parity.md)).
CLI equivalents: `phux agent tree|surface|doc snapshot|follow` and `phux agent
page navigate|click|type|key|scroll|drag|paste|copy`. Pair `--json` with
`--out FILE` on `snapshot`/`follow`; otherwise bytes and metadata share stdout.
Check `bytes` first: a zero-byte update leaves previous file contents.

## Typed documents

Content type is ASCII `type/subtype` with optional `;` parameters, ≤255 bytes,
fixed for the resource life. A publish is ≤4 MiB and must match its family:
`image/png` a PNG, `application/json` parseable, `text/*` and `+xml`/`+json`
UTF-8; other types are opaque bytes. `DocumentTypedV1` bootstrap is one length
byte, the content type, then the newest document.

## Publish your own kind

Open a typed `Document` under a pane and publish whole documents from any
language. `phux agent doc serve` is the pipe contract: it opens under `--pane`
or its own pane and prints JSON lines:

- `{"event":"opened","resource":"@12","parent":"@3",...}` first;
- `{"event":"input","intent":...}` per viewer intent: `navigate` (`url`),
  `click` (`x`,`y`), `type` (`text`), `key` (`key`), `scroll` (`dx`,`dy`),
  `paste` (`text`,`chord`), `activate` (`node`), `drag` (`from`,`to`).

A typed document declares no control class, so only the owner socket sends it
input. Each stdin line `{"text":...}` or `{"base64":...}` replaces it; refused
publishes report on stderr. Across `phux upgrade` it redials and republishes
the same resource; end of stdin ends it, leaving `producer: "gone"`.

```python
import json, subprocess, time
p = subprocess.Popen(["phux", "agent", "doc", "serve", "--type", "text/markdown",
                      "--name", "clock"], stdin=subprocess.PIPE, text=True)
while True:
    p.stdin.write(json.dumps({"text": "# " + time.strftime("%T")}) + "\n")
    p.stdin.flush()
    time.sleep(1)
```

Rust programs can link `phux-client`'s `tree` module. Built-in producers:
`phux agent doc folder PATH` (directory listing `navigate` walks, never above
PATH) and `phux agent doc notifications` (host's recent desktop notifications,
Linux only).

## Standing producers

Each `[[producers]]` in `config.toml` requires `name` and `command` (argv; a
first word `phux` uses the server binary). `[[producers-append]]` takes
`command`; `command-append` is invalid. Each runs in a session named
`producer-<name>`. The server closes only the pane it started there. If you
already have a session of that name it is left alone, and the producer waits
until you rename it.

Producers restart with backoff (1 s doubling to 60 s), survive `phux upgrade`,
and follow `phux config reload`, which names each one it could not start. An entry you changed also takes effect at the
next restart or upgrade. Reload after removing one, before you upgrade: the new
server looks only for the panes of entries it has.

```toml
[[producers]]
name = "downloads"
command = ["phux", "agent", "doc", "folder", "/home/me/Downloads"]
```

## Applications

`phux spawn --app NAME` (MCP `phux_app_open`) opens a pane running `phux agent
app run NAME`, launching and mirroring the app with tied lifetimes:

- `--browser [URL]`: Chromium-family browser with fresh temporary profile and
  debugging port; first page mirrored (control `page`).
- macOS: `open -n -a NAME` starts a new instance; its first window (control
  `window`) and tree are mirrored.
- Linux: NAME is a command or `.desktop` id run in foreground; tree read by
  pid, and on Hyprland the surface is the pid's window.
- Linux `--headless`: app runs in its own headless sway (Xwayland included),
  never on your screen; that 1280x800 display is the surface (control
  `display`), with capture/input/clipboard on that display. sway must be
  installed and ends with the app. For any GUI app a pane starts, see [Private
  displays](./private-displays.md).

App quit closes pane and documents. Killing the pane quits only the app the
helper launched (browser profile removed). A pane holds no macOS capture grant,
so on macOS `phux spawn --app` refuses a non-browser app here: run `phux agent
app run NAME --pane @N` from a terminal holding Screen Recording and
Accessibility, or `--satellite` a [macOS lease](./macos-leases.md), whose
server holds them.

## Agents clicking elements

`phux agent tree click TREE --node ID` or `--name TEXT [--role ROLE]` (MCP
`phux_click_element`) acts on an element. Tree mirrors give nodes an `id`
(child-index path like `0.3.1`, or DevTools `nodeId`) and `frame` in screen
points. It sends an `Activate` intent; the producer presses the node (`AXPress`,
AT-SPI `DoAction(0)`, DevTools click). If refused or with `--pixel`, the node
centre is clicked on the surface beside the tree. App trees take input of
class `window`, so `input@window` applies.

## Standing mirrors

Each `[[mirrors]]` requires `target` for `phux agent surface mirror`:
`display`, `display:OUTPUT`, `App`, or `App:title`. Each runs in a `mirror-*`
session, on the same terms as a [producer's](#standing-producers); names use
lowercase ASCII letters/digits, collapse runs to `-`, drop trailing hyphens (`display:HDMI-A-1` → `mirror-display-hdmi-a-1`).

`phux config reload` updates mirrors; exited mirrors restart with backoff. On
macOS keep the desktop app open: it runs `phux agent surface standing` with
Screen Recording. One provider per server reuses its connection, waits 2 s
between checks, retries a dropped connection once; a failed check keeps the
last mirror list. Mirror command settings:

| Key | Type | Default and limits |
| --- | --- | --- |
| `format` | String | `"png"` or `"jpeg"`; default `"png"` |
| `quality` | Integer | JPEG only, 1–100, default 70 |
| `max-width` | Integer | 1–4294967295 px; omitted uncapped |
| `interval-ms` | Integer | Nonnegative; idle default 1000 ms, floor 100 ms |

```toml
[[mirrors]]
target = "display"
format = "jpeg"
quality = 70
max-width = 1280
interval-ms = 1000
```

## Picking a screen or window

The desktop and phone apps use `MIRROR`: `Targets` → `{targets}` (same as
`phux agent surface targets`); `Start` → `{session, surface}` reusing
`mirror-<target>` (null `surface` after 20 s without live surface); `Stop` →
`{session}` or error 214 if absent (configured mirror 212: remove the
`[[mirrors]]` entry and reload). Listing/window ops need `observe@window`,
display ops `observe@display` (append `:HOST` for satellites). On macOS,
`Targets`/`Start` need the app open on that host or return `UNAVAILABLE` (215).

## Mirror formats and platforms

Frames are PNG/JPEG by signature. Page mirrors default JPEG; window/display
mirrors default PNG; `--format`, `--quality`, `--max-width` are in
[cli](./reference/cli.md#phux-agent-surface-mirror). A frame over 4 MiB
switches a PNG mirror to JPEG; a still-too-large JPEG is refused. Window/
display mirrors capture every `--interval`, faster for 2 s after input; a page
sends a frame per repaint.

On Linux no grant is needed: `phux agent tree mirror APP` reads AT-SPI over
D-Bus; `phux agent surface mirror` captures with `grim` on wlroots (Hyprland,
Sway; window targets need Hyprland), input via virtual-pointer/virtual-keyboard
falling back to `wtype`/`wlrctl`/`ydotool`. On macOS window mirror needs Screen
Recording and input Accessibility, held by the app that started it ([macOS
permissions](./install-options.md#macos-permissions)). Input bursts notify who is in
control and log the sender credential, never the text.

## Supervision

A document's producer is the connection that opened it. `phux ls --json`,
`phux resource show --json`, and `phux_documents` report `producer:
"connected"` or `"gone"` once disconnected; the document keeps its last frame.
A publish to a gone document re-binds the publisher as producer.

`phux upgrade` carries every document whose parent pane crosses as `producer:
"gone"`. A running mirror or `doc serve` redials for up to a minute and
republishes, re-binding the same resource. A stopped capture (display asleep,
session locked) keeps its last frame and retries. A server restart ends
producers: a mirror run as a pane has a recorded command, so `phux restore`
relaunches it into fresh documents; old records are listed as refused and
`phux rm ^KEY` forgets one. `--parent-pid PID` on a mirror exits within a
second of `PID` ending.

## Watch events

[`phux watch --json`](./reference/cli.md#phux-watch) prints one object per
line; dispatch on `event`. Pane events can include `terminal` (`@N`). Stamped
events add `seq`, `ts_ms`, and optionally `actor` (`client`, `credential_id`,
`client_name`). No schema version.

| `event` | Additional fields |
| --- | --- |
| `bell`, `command_started`, `dirty`, `idle`, `document_input` | None |
| `command_finished` | `exit_code` or null |
| `pane_spawned` | `kind`, `parent` (`@N` or null) |
| `pane_closed` | `exit_status` or null |
| `title_changed`, `cwd_changed`, `input_activity` | `title`, `cwd`, `origin` respectively |
| `asked` | `id`, `question`, `suggestions[]`, nullable `elapsed_seconds`, `surface?` (`@N`) |
| `terminal_control` | `lifecycle`, `action`, nullable `exit_status`, `input_holder`, `actor_client` |
| `approval_requested`, `approval_decided` | `id`; decision adds `outcome` |
| `agent_request`, `open_url` | `id`; latter adds `url` |
| `native_agent_result` | `agent_session`, `operation_id`, `disposition`, `detail` |
| `lease_changed` | `resource`, `epoch`, `holder` (actor or null) |
| `journal_gap` | `first_missing`, `last_missing` (inclusive) |
| `source_gap` | `dropped` |
| `unknown` | `tag` |

Record changes share the stream:

| `event` | Additional fields |
| --- | --- |
| `agent_state` | `state` (null on removal), `name`/`kind` when known, `from` if previously observed; current record adds `attention`, optionally `session` |
| `controller_changed` | `terminal`, [controller](./building.md#who-is-typing) or null |
| `ports_changed` | `terminal`, `ports` (null or array of `port`, `address`, `family`, `pid`) |

Server-wide events require `--all`; on one pane or with an unknown name exits 2:

| `event` | Additional fields |
| --- | --- |
| `session_created` | `session`, `name`, `lifetime`, `revision` |
| `session_renamed`, `session_deleted` | `session`, `name`, `revision` |
| `session_project_set` | `session`, nullable `project`, `revision` |
| `session_lifetime_changed` | `session`, `lifetime`, `revision` |
| `intake_changed` | `session`, `awaiting_organization`, `revision` |
| `membership_changed` | `resource`, `from`, `to`, `from_revision`, `to_revision` |
| `resource_created`, `resource_removed` | `resource`, `session`, `kind` |
| `resource_renamed` | `resource`, nullable `name`, `revision` |
| `activation_changed` | `resource`, `activation`, `state`, `outcome` (null, `{exited: code}`, `{signaled: signal}`, `"unobserved"`, `"unknown"`) |
| `arrangement_changed` | `arrangement`, `owner_kind`, `owner`, nullable `revision` |
| `forward_accepted`, `forward_stopped` | `listener`; acceptance adds `forward` |

The frozen 1.0 gate names are `agent_state`, `asked`, `bell`,
`command_finished`, `command_started`, `dirty`, `idle`, `pane_closed`,
`pane_spawned`, `title_changed`, and `unknown`. `--until unknown` matches every
event outside that set (names added after 1.0). Check actual `event` on stdout.
Read the optional [resume cursor](./building.md#follow-events) on stderr.

### On a 2.0 server

`bell`, `command_started`, `command_finished`, `pane_spawned`, `pane_closed`,
`title_changed`, `cwd_changed` and `asked` are the same. `exited` and `killed`
say how the program ended, also while its pane stays. `idle`, `working`,
`needs_you` and `done` are what an agent does, and replace `agent_state`; for a
screen that holds still use `phux wait --idle`. `notify` has the `title` and
`body` of a program's notification. An event that any other creator declares
comes under its own name with its own JSON fields.

With `--all` come `session_created`, `session_renamed` and `session_deleted`,
each with `session` and `name`. There is no
`dirty`, no `seq` and no cursor. After a gap `watch` reads again and prints the
difference.

## Authority

A new kind starts denied. A scoped grant opens a kind only once its spawn
contract opts in (`scoped_child`), then with `CREATE` on the parent Group and
`BIND` on the parent. Window and display grants are separate from terminal
grants and each other (a display shows every app). Who may watch/control which
class is in [authority](./authority.md). A person driving a tree or surface
holds its input lease, which pauses everyone else's input to that pane's
documents ([handing off](./authority.md#handing-off)).

## The seam

A kind's engine owns semantics/codecs. phux owns negotiation, stream and
bootstrap identity, ordering/fences, bounds, routing, and tombstones. A kind
supplies capture/bootstrap capabilities and frame-validity facts via
`ResourceApp`, plus one `KindSpec` row: gate, methods, events, metadata keys,
stream contract (codec tags, [delivery mode](#delivery-modes), geometry,
cursor resume), and spawn contract (parent, `provider`, `native_id`, refused
fields, `scoped_child`). Host command/spawn/upgrade owners interpret authority
and evidence; engines receive exact inputs and retain engine-thread ownership.
Decoder, authorization classifier, hub relay, session attach, and client
kernel consume catalog contracts. Wire `terminal_id` fields carry any kind's
resource id.

## Delivery modes

| Mode | Kinds | Catch-up |
| --- | --- | --- |
| Log | `AgentSession` records | cursor resume or explicit gap |
| Raw stream | Terminal PTY bytes | gap fences generation and rebootstraps |
| Replicated state | Terminal StateSync | deltas against viewer's acknowledged reference |
| Whole document | `AccessibilityTree`, `PixelSurface`, `Document` | newest document; lapped viewer recut |

Replicated state never skips bytes: each viewer gets deltas against what it
acknowledged (`phux_resource::replication::ConsumerSync`). Whole-document
streams take no `FRAME_ACK`; a slow viewer skips intermediate documents. A
client with no recut within 30 s after a hub fence reattaches and reports the
document lost after three empty reattaches.

## Producers

A projection's parent supervises its producer. Only a Terminal can parent
(`ResourceKind::requires_parent`, `can_parent`), so every producer runs in a
pane and inherits supervision, logs, and upgrade survival. Encoding happens in
the producer; the server is a fenced relay with no pixel work.
`SEND_DOCUMENT_INPUT` queues on the producer's connection as an unjournaled
`document_input` event; once gone, intents are refused, never held. On macOS
capture grants belong to the app that starts the producer, not the server.
