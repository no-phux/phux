---
group: build
order: 5
---

# Host operations

The [protocol](./protocol.md) commands that reach the server's host: files,
Git checkout, push, the host checklist, and agent provider endpoints. Tags, verbs, and
feature bits are in the [kinds reference](./reference/kinds.md); check the bit
before sending. A hub relays a request naming a satellite `host` only to a
satellite that advertises the bit, and otherwise refuses
`UNSUPPORTED_SATELLITE_ROUTE`.

## File transfer

`PUT_FILE` uses a live Terminal to pick the destination host; the server picks
the sandbox root and name. Offsets continue the same principal's immutable
upload. Only whole-file digest verification, sync, and rename publish it; a
mismatch discards the partial. Completed files are never TTL-deleted.

`GET_FILE` reads any regular file the server's user can read, by absolute
path, from the server or a named satellite `host`, in chunks of at most
8 MiB. It is `INPUT` on the server. Each chunk is stateless and returns the file's current size; the last
also returns a whole-file SHA-256. Resume from your own offset; never expose
a file whose digest differs.

## Checkout methods

`CHECKOUT` reads and stages the Git checkout a Terminal is in, including its
pull request and checks via the host's `gh`. The server resolves the checkout from the Terminal's working
directory; clients never name a host path.

- Paths are relative to the checkout top. Absolute paths, `..`, `.git`, and
  symlink crossings are refused.
- It is `INPUT` on the Terminal and reaches the whole repository outside
  `.git` (all of `$HOME` for dotfiles tracked there).
- Bodies are JSON: requests at most 64 KiB, answers 4 MiB, text 1 MiB with
  cut text flagged `truncated`. Skip unknown fields; fold unknown enum values
  to `unknown`.
- A refusal is a typed answer; a missing Terminal or denied grant is a
  command error.

An optional trailing byte names the answer contract (none is 1). Under
`CHECKOUT_V2` the server answers contract 2: `show` with a 4 to 64 hex digit
`sha` returns the commit, its changed files, and its patch (send it only with
the bit); a stage that landed but whose status re-read failed answers
`applied` (read status again); a host without `git` refuses
`git_unavailable`. Contract-1 clients never see those two.

[`phux git`](./reference/cli.md#phux-git) and the MCP tool `phux_git` wrap
it. The [types](../crates/phux-protocol/src/checkout.rs) own the shapes.

## Background push

A phone registers a push grant with `SET_METADATA` at `Global` scope under
`phux.push/v1/<device>`:

```json
{"gateway":"https://push.example/v1/push","grant":"<secret>","host":"mini","finished":true}
```

`gateway` is `https://` (or `http://` on loopback), at most 512 bytes.
`grant` is the gateway's bearer, 16 to 256 URL-safe ASCII bytes. `host` is
the server's id on the device, 1 to 128 bytes. `finished` is optional.
At most 32 grants are kept; deleting the key withdraws one.

The server notifies only grants whose writing connection is gone, with one
unretried `POST` to `gateway` and `Authorization: Bearer <grant>`:

```json
{"schema_version":1,"host":"mini","pane":"local:7","question":"q1","action":"reply"}
{"schema_version":1,"host":"mini","pane":"local:7","question":"blocked","action":"open"}
{"schema_version":1,"host":"mini","pane":"local:7","action":"finished"}
{"schema_version":1,"host":"mini","pane":"server","question":"<approval id>","action":"approve"}
```

`pane` is `local:<id>` or `satellite:<host>:<id>`. Nothing else leaves the
host.

- `reply`: on an `asked` event, once per question id per pane until that
  question is retracted.
- `open`: when the agent record enters `blocked` with no ask pending.
  `blocked` is not a question id; an answer to it is refused.
- `finished`: to `finished` grants only, when the agent record goes from
  `working` straight to `done`.
- `approve`: when an action is held for [approval](./security.md). The device
  reads `phux.approval/v1/<id>` and writes `approve` or `deny` to
  `phux.approval.decide/v1/<id>`. `pane` is the action's one Terminal, or
  `server`.

A gateway MUST refuse an unknown `action` rather than alert it as an ask.

## Live Activity

A phone keeps its Lock Screen card current while its app is closed by
writing the same object as a push grant under `phux.live/v1/<device>`, with
`gateway` its Live Activity endpoint (`finished` is ignored). The same bounds
and 32-grant cap apply.

While the connection that wrote the key is gone, the server checks every
five seconds and, when the counts differ from what that key was last sent
(or the phone has just left), makes one unretried `POST` with the grant as
bearer:

```json
{"schema_version":1,"host":"mini","waiting":1,"working":2}
```

`waiting` counts agents whose record is `blocked` plus actions held for
approval; `working` counts records in `working`. Nothing else leaves the
host. `waiting` and `working` both 0 ends the card.

## Shares

`SHARE` (command tag `0x59`, `features_ext2.SHARE`) reads, writes, edits,
moves, lists, removes, and searches files in a folder named in `[share]`.
The bit is advertised by default. `[share] enabled = false` clears it and
the command is `UNAVAILABLE`. It is the owner socket only, on the server's
existing endpoint. A hub with no `[[share.entries]]` lists nothing and
does not create a store. See [shares](./share.md).

The body is JSON, at most 1 MiB. Operations are `read`, `write`, `edit`,
`ls`, `rm`, `restore`, `mv`, and `grep`. A write carries at most 64 KiB
of `data`. The answer is JSON in `CommandValue::Json`: `read`, `write`,
`edited`, `ls`, `removed`, `restored`, `moved`, `grep`, or `error` with
`stale_revision`, `not_found`, `invalid_path`, `too_large`, `forbidden`,
`conflict`, `invalid_pattern`, or `cursor_expired`. `too_large` carries
`detail` naming the limit. `stale_revision` includes `current_rev` and
`current_sha`. Unknown fields on a request are refused.

For multipart writes, send a fresh random UUID encoded as 32 lowercase
hex digits in `upload_id` on every chunk. `end: false` stages bytes; a
nonzero `offset` must match that upload's staged length for the same
caller, share, and path. The server refuses unidentified multipart chunks.
A one-shot write (`offset: 0`, `end: true`) can omit `upload_id`. This is
independent of the optional `idempotency_key`, which replays a published
answer within the same caller, share, and path.

## Host checklist

`HOST_CHECKLIST` answers the `checklist` document of the host's
`phux doctor --json`, or `UNAVAILABLE` with the reason. It needs `INVENTORY`
on the server.

## Agent provider endpoints

`AGENT_SESSION_ENDPOINT` (feature `AGENT_SESSION_ENDPOINT`) names an
agent session and answers where its provider's own server listens on the
server's host, with the credential to use it. A client then talks to that
server directly; a remote client reaches the port through a TCP forward
(`LocalForwards::ensure` in `phux-client-runtime`).

- It is `INPUT` on the session's parent Terminal and `INPUT` on the server:
  the grant that types into the pane and the grant that opens a forward. A
  grant naming only the session, its Group, or the host is not enough.
  [Security](./security.md#agent-provider-endpoints) explains why.
- The answer is JSON (at most 16 KiB): `{"kind":"endpoint","provider",
  "url","port","auth"}` or `{"kind":"refused","code","message"}`. `auth` is
  `{"scheme":"none"}` or `{"scheme":"basic","username","password"}`. Skip
  unknown fields; fold an unknown `kind`, `scheme`, or `code` to `unknown`.
  The [types](../crates/phux-protocol/src/agent_endpoint.rs) own the shapes.
- `url` is always `http://` on a loopback address with an explicit port and
  no path, user info, query, or fragment.
- A missing resource is `NOT_FOUND`, one that is not an agent session
  `INVALID_COMMAND`, a denied grant `PERMISSION_DENIED`: command errors.
  Everything else is a typed refusal.

| Code | Means |
| --- | --- |
| `no_endpoint` | The session's provider has no endpoint data. |
| `forward_disabled` | A remote caller, and `[forward] tcp = false`. |
| `no_process` | The pane has no live program, or its environment is unreadable. |
| `not_shared_service` | The program runs a server of its own (`opencode --server URL`, `--standalone`), or its arguments are unreadable. |
| `missing` | No registration file where the program's environment puts it. |
| `untrusted` | The file is not a regular file the server's user owns that no one else can write. |
| `malformed` | The file is not JSON, is over 64 KiB, or lacks a required field. |
| `stale` | The registered process has exited, or nothing accepts on the port. |
| `not_loopback` | The registered URL is not plain HTTP on a loopback address. |

Where to look comes from the provider's [agent manifest](./agents.md#agent-states)
`[endpoint]` table, not from code. The server reads the session's pane
program: the foreground process group leader, or, when the leader isn't one
of the manifest's `binaries`, the first process in that same group that is.
That is the provider phux's ACP host runs as its child (`opencode acp`);
nothing outside the pane's foreground group is read. It reads the program's
arguments, to refuse a private server, and its `HOME` and named directory
variables, to find the file where that program would. OpenCode's background service writes
`$XDG_STATE_HOME/opencode/service.json` (else
`~/.local/state/opencode/service.json`) with `url`, `password`, and `pid`,
and takes HTTP Basic `opencode:<password>`. Sessions an `opencode acp`
process opens are visible to that service, so the endpoint serves them too.

A program with a private server can be supported once phux can learn its
address and credential: its URL from the arguments and its password from
its environment, or the program reporting both itself. Until then it is
`not_shared_service`.

A hub does not relay the request: a satellite session fails closed with
`PERMISSION_DENIED`. An older server lacks the bit; check it first. An
older client reading a newer answer kind settles the request
`UNREADABLE_REPLY`.
