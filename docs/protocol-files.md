---
group: build
order: 5
---

# Host operations

Check the host's feature bits before requesting files, Git data, push notifications or, of a
1.x server, agent endpoints.

The [schema](./spec/wire-schema.json) lists [protocol](./protocol.md)
tags. A hub returns `UNSUPPORTED_SATELLITE_ROUTE`
if the selected satellite lacks the required bit.

## File transfer

`PUT_FILE` picks the destination host through a live Terminal; the server
chooses sandbox root and name. Offsets continue the same principal's immutable
upload. Only whole-file digest verification, sync, and rename publish it; a
mismatch discards the partial. Partial uploads expire; completed files are
never TTL-deleted.

A file read takes any regular file the server's user can read, by absolute
path, from the server or a named satellite `host`, in chunks of at most 8 MiB.
It is `INPUT` on the server. Each chunk is stateless and returns current size;
the last also returns a whole-file SHA-256. Resume from your own offset; never
expose a file whose digest differs.

## Checkout methods

`CHECKOUT` reads/stages the Git checkout a Terminal is in, including pull
request and checks via the host's `gh`. The server resolves the checkout from
the Terminal's working directory; clients never name a host path.

- Paths are relative to checkout top; absolute paths, `..`, `.git`, and
  symlink crossings are refused.
- It is `INPUT` on the Terminal and reaches the whole repository outside
  `.git` (all of `$HOME` for dotfiles tracked there).
- Bodies are JSON: requests ≤64 KiB, answers 4 MiB, text 1 MiB with cut text
  flagged `truncated`. Skip unknown fields; fold unknown enums to `unknown`.
- A refusal is a typed answer; a missing Terminal or denied grant is a command
  error.

An optional trailing byte names the answer contract (none is 1). Under
`CHECKOUT_V2` the server answers contract 2: `show` with a 4–64 hex `sha`
returns the commit, changed files, and patch (send only with the bit); a stage
that landed but whose status re-read failed answers `applied` (read status
again); a host without `git` refuses `git_unavailable`. Contract-1 clients
never see those two.

Under `features_ext2.CHECKOUT_WAIT`, `{"op":"wait","seen":""}` tells of what
is written. The answer `{"kind":"stamp","stamp":"…"}` comes at once when the
stamp is not `seen`, else when the checkout, its branch or a changed file is
another, and after about 20 s in any case; send its stamp as the next `seen`.
With `path`, absolute or from the Terminal's folder, it is about that one file.
A connection has at most 16 waits, `SHARE` feeds among them.

[`phux git`](./reference/cli.md#phux-git) and MCP
`phux_git` wrap it; [`checkout.rs`](../crates/phux-protocol/src/checkout.rs)
owns the shapes.

## Background push

A phone registers a push grant with `SET_METADATA` at `Global` scope under
`phux.push/v1/<device>`:

```json
{"gateway":"https://push.example/v1/push","grant":"<secret>","host":"mini","finished":true}
```

`gateway` is `https://` (or loopback `http://`), ≤512 bytes; `grant` is 16–256
URL-safe ASCII bytes; `host` is 1–128 bytes; `finished` optional. At most 32
grants are kept; deleting the key withdraws one.

The server notifies only grants whose writing connection is gone, with one
unretried `POST` to `gateway` and `Authorization: Bearer <grant>`:

```json
{"schema_version":1,"host":"mini","pane":"local:7","question":"q1","action":"reply"}
{"schema_version":1,"host":"mini","pane":"local:7","question":"blocked","action":"open"}
{"schema_version":1,"host":"mini","pane":"local:7","action":"finished"}
{"schema_version":1,"host":"mini","pane":"server","question":"<approval id>","action":"approve"}
```

`pane` is `local:<id>` or `satellite:<host>:<id>`; nothing else leaves the
host. `reply`: on an `asked` event once per question id per pane until
retracted. `open`: agent record enters `blocked` with no ask pending (`blocked`
is not a question id; answering it is refused). `finished`: to `finished`
grants only, when the record goes `working` straight to `done`. `approve`:
when an action is held ([approval](./security.md)); device reads
`phux.approval/v1/<id>` and writes `approve`/`deny` to
`phux.approval.decide/v1/<id>`; `pane` is the action's one Terminal or
`server`. A gateway MUST refuse an unknown `action`, never alert it as an ask.

## Live Activity

A closed-app Lock Screen card uses the same grant object under
`phux.live/v1/<device>`, with `gateway` the Live Activity endpoint (`finished`
ignored); same bounds and 32-grant cap. While the writing connection is gone,
the server checks every five seconds and, when counts differ from what that
key was last sent (or the phone just left), makes one unretried `POST` with the
grant as bearer:

```json
{"schema_version":1,"host":"mini","waiting":1,"working":2}
```

`waiting` = agents `blocked` + held approvals; `working` = `working` records.
Nothing else leaves the host; both 0 ends the card.

The server takes the same object from the `host.away` method, as `to` beside
the `device`: 1 to 64 letters, digits, `-` and `_`. Without `to` it posts no
more. Only the owner's own devices may ask, and what one left goes with its
pairing.

## Host checklist

`HOST_CHECKLIST` answers the `checklist` document of the host's `phux doctor
--json`, or `UNAVAILABLE` with the reason. It needs `INVENTORY` on the server.

## A pane's agent as a conversation

A 2.0 server has [a plugin](./plugin-talks.md) read what was said, and shows that as an
output of the agent's session block (creator `phux.agent`, flavor `session`, bound to the
terminal's block). phux 2.2 and older talk with OpenCode themselves. After that a plugin
that comes with phux does, and any plugin may say that it can write too.

- **Is it there?** `detail.talk` in the block's status: absent, there is only the terminal;
  `{}`, open it; `{"why":"..."}`, it can't be, and that is why. With `can`, only the methods
  in it work: `{"can":[]}` is a conversation that is only read.
- **Did it begin?** An agent at its first screen has no conversation, and OpenCode names the
  next one: `detail.fresh` is that, in place of `detail.native_id`. It is `live` with no entries, and
  the first `tell` begins it. The block stays the same. What the agent refuses leaves nothing there.
- **Read:** `VIEW_OPEN` of the output `conversation` in the format `talk/1`. The cut is
  `{"entries","older","state"}`, each piece of output `{"changes":[...]}`. A cut can come
  again at any time and replaces all. Never sort entries, and never read an id.
- **Write:** `BLOCK_CALL` of `tell` (`agent.tell/1`, `{"pane","text"}`) or `stop`
  (`agent.stop/1`, `{"pane"}`). `pane` is the key of the terminal's block. The same
  `tell` with the same operation is said once, so send it again when the line broke.
- **Questions** are the asks of the session block, answered with `ASK_ANSWER`.

| `phase` | Means |
| --- | --- |
| `joining` | The server is asking the agent. Keep what you showed. |
| `live` | Up to date. Only now can something be said. |
| `away` | The agent is not reached, `why` says it. It is tried again. |
| `refused` | The conversation is gone. |

[`talk.rs`](../crates/phux-protocol/src/v2/talk.rs) has the shapes and limits, and
[`talk.json`](../crates/phux-protocol/tests/v2/talk.json) has examples with what comes of
them. [Security](./agent-security.md#conversations-of-an-agent) has who may do it.

## Agent provider endpoints

Only a 1.x server answers this. One of 2.0 has
[the conversation itself](#a-panes-agent-as-a-conversation) and gives out no password.

`AGENT_SESSION_ENDPOINT` (feature `AGENT_SESSION_ENDPOINT`) names an agent
session and answers where its provider's own server listens on the server's
host, with credentials. The client talks directly; remote clients reach the
port through a TCP forward.

- It needs `INPUT` on the session's parent Terminal and `INPUT` on the server
  (typing grant + forward grant); a grant naming only the session, its Group,
  or host is not enough ([security](./agent-security.md#agent-provider-endpoints)).
- Answer JSON (≤16 KiB): `{"kind":"endpoint","provider","url","port","auth"}`
  or `{"kind":"refused","code","message"}`. `auth` is `{"scheme":"none"}` or
  `{"scheme":"basic","username","password"}`. Skip unknown fields; fold
  unknown `kind`/`scheme`/`code` to `unknown`.
  [`agent_endpoint.rs`](../crates/phux-protocol/src/agent_endpoint.rs) owns the
  shapes.
- `url` is always `http://` on a loopback address with explicit port and no
  path, user info, query, or fragment.
- Missing resource is `NOT_FOUND`, non-agent-session `INVALID_COMMAND`, denied
  grant `PERMISSION_DENIED` (command errors); everything else is a typed
  refusal:

| Code | Means |
| --- | --- |
| `no_endpoint` | Provider has no endpoint data. |
| `forward_disabled` | Remote caller and `[forward] tcp = false`. |
| `no_process` | No live program, or its environment is unreadable. |
| `not_shared_service` | Program runs its own server (`opencode --server URL`, `--standalone`) or arguments are unreadable. |
| `missing` | No registration file where the program's environment puts it. |
| `untrusted` | File is not a regular file owned by the server user and closed to other writers. |
| `malformed` | File is not JSON, over 64 KiB, or lacks a required field. |
| `stale` | Registered process exited, or nothing accepts on the port. |
| `not_loopback` | Registered URL is not plain HTTP on loopback. |

Where to look comes from the provider's [agent manifest](./agent-reference.md#agent-states)
`[endpoint]` table. The server reads the session pane's foreground process
group leader, or the first matching `binaries` process in that group (that is
`opencode acp`); nothing outside the foreground group is read. It reads
arguments to refuse a private server, and `HOME`/named directory variables to
find registration. OpenCode's background service writes
`$XDG_STATE_HOME/opencode/service.json` (else
`~/.local/state/opencode/service.json`) with `url`, `password`, `pid`, taking
HTTP Basic `opencode:<password>`. Sessions an `opencode acp` opens are visible
to that service.

A hub does not relay the request: a satellite session fails closed with
`PERMISSION_DENIED`. Check the feature bit first; an older client reading a
newer answer kind settles `UNREADABLE_REPLY`.
