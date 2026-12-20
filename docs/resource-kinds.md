---
group: build
order: 6
---

# Resource kinds beyond terminals

Run headless processes and publish trees, frames and typed documents.
See [methods and grants](./reference/kinds.md).

## Headless processes

`Process` runs a program in a session without a terminal, PTY or pane.
`phux server --no-seed` skips the initial shell. To avoid restoring
sessions, use a separate socket and clean state. In another shell on
the same local owner socket:

```sh
phux new --empty --json -s jobs
session=$(phux ls --json | jq -r '.sessions[] | select(.name == "jobs") | .key')
op=$(openssl rand -hex 16)
phux process create --session "$session" --operation "$op" --cwd / \
  -- /bin/true > created.json
phux resource execution --request-json \
  "$(jq -c '{execution:.execution_ref,timeout_secs:10}' created.json)"
```

Use absolute paths for the program and working directory. The server
runs argv directly with no inherited environment and all three standard
streams on `/dev/null`. Save output to a file. The program has the server
user's filesystem and network access, with no sandbox. Creation and
lookup require the local owner connection without delegation.

Success from `create` means the server recorded the launch request.
Inspect the [exact execution result](./scripting.md#exact-execution-results)
for the actual outcome. If the reply was lost, look up the original request:

```sh
phux process operation --session "$session" --operation "$op"
phux resource list --session "$session"
```

`process create` and `process operation` print JSON with `authority`,
`session`, `resource`, `idempotency_key`, `execution_ref` and `replayed`.
If the original activation is unavailable, `execution_ref` is null.
`process stop` returns `accepted: true`, the stop's `idempotency_key`
and the supplied `execution_ref`. These receipts omit `schema_version`.

`resource list` includes durable members without live pane handles. `ls`
counts them in session membership but omits them from its live pane list.

To force-stop a running process, use its exact execution reference and a
fresh operation ID. Confirm at the prompt or pass `--yes` in scripts.
Keep that ID if you need to repeat the stop request:

```sh
stop=$(openssl rand -hex 16)
phux process stop --yes --operation "$stop" \
  --execution-json "$(jq -c .execution_ref created.json)"
```

Acceptance records the request. Read `resource execution` to confirm the
exit. The server signals the child's process group. Descendants that leave
the group can survive. Killing the entire session requests a graceful stop
before escalating to a forced stop.

Lookup never launches a program. The server retains operation records for
up to 24 hours or 10,000 newer operations. After eviction, reusing an ID can
run the command again. Reconcile unknown outcomes before retrying. A server
crash can leave a surviving process or an unobserved exit. Active processes
block live server upgrades. A cold start does not rerun a saved process.

### Execution observations

`resource execution` takes an `execution` object: full `authority` and
`resource` keys, a positive `activation` and a nonzero 32-hex `instance`.
Only `timeout_secs` (1–3600) may accompany it. Omit it for one read.
Invalid input exits 2 with `error.code: "invalid_argument"` on stderr.

The nullable `observation` repeats `activation` and `instance` and adds:

| Field | Values |
| --- | --- |
| `state` | `starting`, `running`, `stopping`, `completed`, `failed`, `lost`, `abandoned`, `unknown` |
| `outcome` | Null or an object with `type`: `exited` adds `code`, `signaled` adds `signal`, `unobserved` has neither. Handle unknown types. |
| `diagnostic` | Null or `stage` and nullable `errno`. Only `pty`, `spawn`, `cwd`, `exec` establish failure before the requested program ran. `handshake` and `engine` leave that uncertain. |
| `persistence_pending` | While true the reported state is the last committed state. A wait continues even if that state looks final. |

A `lost` execution may still run. Check the [result status](./scripting.md#exact-execution-results)
before acting on an observation.

## Document resources

Besides `Terminal` and `AgentSession`, the host carries three
whole-document kinds:

- `AccessibilityTree`: an application's or page's tree as JSON.
- `PixelSurface`: a window's, display's or page's frames, PNG or JPEG.
- `Document`: whole documents of one content type fixed at open
  ([typed documents](#typed-documents)).

Each is a pane child, survives restore and reconnect, and is named for what it observes (`--app Safari`,
`display`, a page's title) or by its `--name`. Clients draw a document by
its type: images as images, JSON pretty-printed, Markdown through the
[Markdown viewer](./config.md#markdown-viewer), other text as source (HTML
is not rendered). A client attaches only the kinds its `HELLO` lists, so a
document-only client needs no Terminal codec.

Document streams are read-only. Typing, paste and resizing do not reach the
source; input goes to the producer as typed intents
([producers](#producers)). Closing a placement leaves the producer and other
viewers running.

Prefer meaning over pixels: an application integration (DevTools for a
browser) first, then the accessibility tree, then pixels. Agents read and
drive documents over MCP: `phux_documents` lists them with their `control`,
`phux_tree_snapshot` and `phux_tree_wait` read a tree,
`phux_surface_snapshot` returns a frame, and the `phux_document_*` tools send
one intent each ([parity](./reference/parity.md)). The CLI equivalents are
`phux agent tree|surface|doc snapshot|follow` and `phux agent page
navigate|click|type|key|scroll|drag|paste|copy`.

For `agent doc` and `agent surface`, pair `--json` with `--out FILE` on
`snapshot` and `follow`. Otherwise the raw bytes and JSON metadata share
stdout. Check `bytes` before reading the file: a zero-byte update leaves
any previous contents in place.

## Typed documents

A content type is ASCII `type/subtype` with optional `;` parameters, at
most 255 bytes, fixed for the resource's life. A publish is at most 4 MiB
and must match its type family: `image/png` must be a PNG,
`application/json` must parse, `text/*` and `+xml`/`+json` must be UTF-8;
any other type is opaque bytes. The bootstrap (`DocumentTypedV1`) is one
length byte, the content type, then the newest document, so a late viewer
learns the type.

## Publish your own kind

Any program adds a kind without a client change: open a typed `Document`
under a pane and publish whole documents. `phux agent doc serve` is the
contract over a pipe, from any language. It opens the document under
`--pane`, or its own pane, and prints JSON lines:

- `{"event": "opened", "resource": "@12", "parent": "@3", ...}` first;
- `{"event": "input", "intent": ...}` per viewer intent: `navigate` (`url`),
  `click` (`x`, `y`), `type` (`text`), `key` (`key`), `scroll` (`dx`, `dy`),
  `paste` (`text`, `chord`), `activate` (`node`), `drag` (`from`, `to`).

A typed document declares no control class, so only the owner socket sends
it input. Each stdin line `{"text": ...}` or `{"base64": ...}` replaces the
document; a refused publish is reported on stderr. Across `phux upgrade` it
redials and republishes the same resource. End of stdin ends it, leaving the
document `producer: "gone"`.

```python
import json, subprocess, time
p = subprocess.Popen(["phux", "agent", "doc", "serve", "--type", "text/markdown",
                      "--name", "clock"], stdin=subprocess.PIPE, text=True)
while True:
    p.stdin.write(json.dumps({"text": "# " + time.strftime("%T")}) + "\n")
    p.stdin.flush()
    time.sleep(1)
```

Rust programs can link `phux-client`'s `tree` module instead.
Two producers ship built in: `phux agent doc folder PATH` (a directory
listing that `navigate` walks, never above PATH) and `phux agent doc
notifications` (the host's recent desktop notifications; Linux only).

## Standing producers

Each `[[producers]]` in `config.toml` requires `name` and `command`
(argv; initial `phux` uses the server binary). To extend a layer, use
`[[producers-append]]` with `command`. `command-append` is invalid.
Reserve `producer-<name>` sessions. Producers restart with backoff (1 s
doubling to 60 s), survive `phux upgrade` and follow `phux config reload`.

```toml
[[producers]]
name = "downloads"
command = ["phux", "agent", "doc", "folder", "/home/me/Downloads"]
```

## Applications

`phux spawn --app NAME` (MCP `phux_app_open`) opens a pane running
`phux agent app run NAME`, which launches the app, mirrors it against that
pane, and ties their lifetimes together:

- `--browser [URL]`: a Chromium-family browser with a fresh temporary
  profile and a debugging port; its first page is mirrored (control `page`).
- macOS: `open -n -a NAME` starts a new instance, never an existing one; its
  first window (control `window`) and its tree are mirrored.
- Linux: NAME is a command or `.desktop` id run in the foreground; the tree
  is read by pid, and on Hyprland the surface is the pid's window.
- Linux with `--headless`: the app runs in its own headless sway (Xwayland
  included), never on your screen, and that whole 1280x800 display is the
  surface (control `display`). Its capture, input and clipboard stay on that
  display. sway must be installed; it ends with the app. For any GUI app a
  pane starts, see [Private displays](./private-displays.md).

The app quitting closes the pane and its documents. Killing the pane quits
only the app the helper launched (a browser's profile is removed). A pane
holds no macOS capture grant, so on macOS `phux spawn --app` refuses a
non-browser app: run `phux agent app run NAME --pane @N` from a terminal
that holds Screen Recording and Accessibility instead.

## Agents clicking elements

`phux agent tree click TREE --node ID` or `--name TEXT [--role ROLE]` (MCP
`phux_click_element`) acts on an element instead of a pixel. Tree mirrors
give every node an `id` (child-index path such as `0.3.1`, or a page's
DevTools `nodeId`) and a `frame` in screen points. The click sends an
`Activate` intent; the producer presses the node (`AXPress`, AT-SPI
`DoAction(0)`, or a DevTools click). If the tree refuses it, or with
`--pixel`, the node's centre is clicked on the surface beside the tree. App
trees take input of class `window`, so the same `input@window` grant
applies.

## Standing mirrors

Each `[[mirrors]]` in `config.toml` requires a `target` string for
`phux agent surface mirror`: `display`, `display:OUTPUT`, `App` or
`App:title`. Reserve `mirror-*` for these sessions. Like `producer-*`,
names use lowercase ASCII letters and digits, collapse other runs to `-`
and drop trailing hyphens: `display:HDMI-A-1` → `mirror-display-hdmi-a-1`.

`phux config reload` updates mirrors. Exited mirrors restart with backoff.
On macOS keep the desktop app open: it runs `phux agent surface standing` with Screen
Recording access. One provider per server reuses its connection, waits 2 s
between checks and retries a dropped connection once. A failed check keeps
the last mirror list. The mirror command validates these optional settings:

| Key | Type | Default and limits |
| --- | --- | --- |
| `format` | String | `"png"` or `"jpeg"`; defaults to `"png"` |
| `quality` | Integer | JPEG only, 1–100, default 70 |
| `max-width` | Integer | 1–4294967295 pixels; omitted leaves width uncapped |
| `interval-ms` | Integer | Nonnegative; idle interval defaults to 1000 ms, with a 100 ms floor |

```toml
[[mirrors]]
target = "display"
format = "jpeg"
quality = 70
max-width = 1280
interval-ms = 1000
```

## Picking a screen or window

The desktop and phone apps use `MIRROR`:

- `Targets` → `{targets}`; same list as `phux agent surface targets`.
- `Start` → `{session, surface}`; reuses `mirror-<target>`. Without a live
  surface after 20 s, `surface` is null.
- `Stop` → `{session}` or error 214 if absent. For a configured mirror
  (212), remove the `[[mirrors]]` entry and reload.

Listing and window operations need `observe@window`; display operations
need `observe@display` (append `:HOST` for satellites). On macOS, `Targets`
and `Start` need the app open on that host or return `UNAVAILABLE` (215).

## Mirror formats and platforms

Frames are PNG or JPEG, told apart by signature. Page mirrors default to
JPEG, window and display mirrors to PNG; `--format`, `--quality` and
`--max-width` are in [cli](./reference/cli.md#phux-agent-surface-mirror). A
frame over 4 MiB switches a PNG mirror to JPEG; a JPEG still too large is
refused, so lower `--max-width`. A window or display mirror captures every
`--interval`, faster for two seconds after input; a page sends a frame on
each repaint.

On Linux neither mirror needs a grant. `phux agent tree mirror APP` reads
AT-SPI over D-Bus. `phux agent surface mirror` captures with `grim` on a
wlroots compositor (Hyprland, Sway); window targets need Hyprland. Input
uses the wlroots virtual-pointer and virtual-keyboard protocols, falling
back to `wtype` and `wlrctl` or `ydotool`. On macOS the window mirror needs
Screen Recording, and input needs Accessibility, both held by the app that
started it ([macOS permissions](./install.md#macos-permissions)).

While input arrives the host notifies who is in control and logs each
burst with the sender's credential, never the text.

## Supervision

A document's producer is the connection that opened it. `phux ls --json`,
`phux resource show --json` and `phux_documents` report `producer:
"connected"`, or `"gone"` once it disconnects; the document keeps its last
frame. A publish to a gone document re-binds the publisher as producer.

`phux upgrade` carries every document whose parent pane crosses, as
`producer: "gone"`. A running mirror or `doc serve` redials for up to a
minute and republishes, re-binding the same resource. A surface whose
capture stops yielding frames (display asleep, session locked) keeps its
last frame and retries.

A server restart ends producers. A mirror run as a pane has a recorded
command, so `phux restore` relaunches it into fresh documents; old document
records are listed as refused, and `phux rm ^KEY` forgets one. `--parent-pid
PID` on a mirror exits within a second of `PID` ending.

## Watch events

[`phux watch --json`](./reference/cli.md#phux-watch) prints one object
per line. Dispatch on `event`. A pane event can include `terminal` (`@N`).
Stamped events add `seq`, `ts_ms` and optionally `actor` (`client`,
`credential_id`, `client_name`). The stream has no schema version.

| `event` | Additional fields |
| --- | --- |
| `bell`, `command_started`, `dirty`, `idle`, `document_input` | None |
| `command_finished` | `exit_code` or null |
| `pane_spawned` | `kind`, `parent` (`@N` or null) |
| `pane_closed` | `exit_status` or null |
| `title_changed`, `cwd_changed`, `input_activity` | Respectively `title`, `cwd`, `origin` |
| `asked` | `id`, `question`, `suggestions[]`, nullable `elapsed_seconds` |
| `terminal_control` | `lifecycle`, `action`, nullable `exit_status`, `input_holder`, `actor_client` |
| `approval_requested`, `approval_decided` | `id`; the decision adds `outcome` |
| `agent_request`, `open_url` | `id`; the latter adds `url` |
| `native_agent_result` | `agent_session`, `operation_id`, `disposition`, `detail` |
| `lease_changed` | `resource`, `epoch`, `holder` (actor or null) |
| `journal_gap` | `first_missing`, `last_missing` (inclusive) |
| `source_gap` | `dropped` |
| `unknown` | `tag` |

Record changes use the same stream:

| `event` | Additional fields |
| --- | --- |
| `agent_state` | `state` (null on removal), `name` and `kind` when known, `from` if previously observed. A current record adds `attention` and optionally `session`. |
| `controller_changed` | `terminal`, [controller](./building.md#who-is-typing) or null |
| `ports_changed` | `terminal`, `ports` (null or an array of `port`, `address`, `family`, `pid` records) |

These `--until` names require `--all`. Using one on a pane or supplying
an unrecognized event name exits 2.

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
| `activation_changed` | `resource`, `activation`, `state`, `outcome` (null, `{exited: code}`, `{signaled: signal}`, `"unobserved"` or `"unknown"`) |
| `arrangement_changed` | `arrangement`, `owner_kind`, `owner`, nullable `revision` |
| `forward_accepted`, `forward_stopped` | `listener`; acceptance adds `forward` |

For compatibility, `--until unknown` also matches every event added
after the original set: `agent_state`, `asked`, `bell`, `command_finished`,
`command_started`, `dirty`, `idle`, `pane_closed`, `pane_spawned`,
`title_changed`, `unknown`. Check the actual `event` on stdout.
Read the optional [resume cursor](./building.md#follow-events) on stderr.

## Authority

A new kind starts denied. A scoped grant opens a kind only once its spawn
contract opts in (`scoped_child`), and then with `CREATE` on the parent's
Group and `BIND` on the parent. Window and display grants are separate from
terminal grants and from each other: a display shows every app on the
machine. Who may watch and control which class is in
[authority](./authority.md).

## The seam

A kind's engine owns its semantics and codecs. phux owns negotiation,
stream and bootstrap identity, ordering and fences, bounds, routing and
tombstones. A kind supplies capture/bootstrap capabilities and frame-validity
facts through `ResourceApp`, plus one `KindSpec` row in the catalog: gate,
methods, events, metadata keys, stream contract (codec tags,
[delivery mode](#delivery-modes), geometry, cursor resume), and spawn contract
(parent, `provider`, `native_id`, refused fields and `scoped_child`).
Private host command, spawn and upgrade owners interpret authority and
resource evidence; kind engines receive their exact inputs and retain their
engine-thread ownership. The decoder, authorization classifier, hub relay,
session attach and client kernel consume the catalog contracts.
Wire `terminal_id` fields carry any kind's resource id.

## Delivery modes

| Mode | Kinds | Catch-up |
| --- | --- | --- |
| Log | `AgentSession` records | resume from a cursor, or an explicit gap |
| Raw stream | Terminal PTY bytes | a gap fences the generation and rebootstraps |
| Replicated state | Terminal StateSync | deltas against the viewer's acknowledged reference |
| Whole document | `AccessibilityTree`, `PixelSurface`, `Document` | the newest document; a lapped viewer is recut |

Replicated state never skips bytes: each viewer gets deltas against what it
acknowledged (`phux_resource::replication::ConsumerSync`). A whole-document
stream takes no `FRAME_ACK`; a slow viewer skips intermediate documents. A
client that sees no recut within 30 s after a hub fence re-attaches, and
reports the document lost after three empty re-attaches.

## Producers

A projection's parent supervises its producer. Only a Terminal can parent
(`ResourceKind::requires_parent`, `can_parent`), so every producer runs in a
pane and inherits supervision, logs and upgrade survival. Encoding happens
in the producer; the server stays a fenced relay and does no pixel work.
`SEND_DOCUMENT_INPUT` is queued on the producer's own connection as an
unjournaled `document_input` event. Once the producer is gone the intent is
refused, never held. On macOS the capture grants belong to the app that
starts the producer, not the server.
