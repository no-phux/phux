---
group: connect
order: 3
nav: Control access
---

# Security

**Any program running as the server's user can control the local socket.**
Use separate OS accounts when programs must be isolated from each other.

| Who needs access? | Start here |
| --- | --- |
| Your own device | [Pair it](./remote-reference.md#pairing-with-a-link). Treat the credential as full access. |
| A script or collaborator | Issue a [read-only key](#read-only-keys). Grant only the actions needed. |
| Somebody who is to look, in a browser | A [share link](#share-links); it ends by itself. |
| Managed devices | Check `phux policy --json` on a [pilot machine](./enterprise-security.md). |

Review [outbound connections](./privacy.md) and test [network plugins](./network-plugins.md)
separately. A TCP provider for WebSockets cannot enforce QUIC policy.

To stop another client typing while you handle a prompt, press `C-a W` in the
terminal UI, then `C-a g` when done. `phux take --ttl 10m @7` holds input for
your principal until the TTL or `phux give @7`.

## Scopes

Every enrolled credential carries a scope ceiling: one or more
`<verb>[,<verb>...]@<selector>` grants. Verbs and selectors are listed under
[`phux workload add-key`](./reference/cli.md#phux-workload-add-key).
`phux host add` and `phux pair` enroll a device with full control. Anything
narrower is minted on the serving host: for one block with
[`phux pair --only`](./remote-reference.md#inviting-somebody-to-one-block), and for
all else by hand with `phux workload add-key`, from a certificate signing request
the client generated; input containing a private key is refused.

```sh
phux workload authority --init     # create the CA once; prints the pinned fingerprint
phux workload list                 # id, scope, principal, active
phux workload grant sha256:ID observe@display
phux workload ungrant sha256:ID observe@display
phux workload revoke sha256:ID
```

A grant applies at the device's next connection. Ungranting or revoking ends
live connections that relied on it, with no restart. `--principal` (`human`
or `automation`) decides input-lease precedence, never scope.

`phux host renew` gives a computer that was added over ssh a new key in the
place of the old one: same scopes, same entry in the list, and the time the old
one was made for: an hour gives an hour. The old key's connections end, and the
entry has the new key's id. What breaks off, the next `phux host renew`
finishes. A revoked key is not renewed, and neither is one that came by a link:
that takes a new link. For other rights, use `grant`, or add the computer again
with `phux host add`.

## Read-only keys

Two narrow examples: a CI runner that lists sessions but reads nothing, and a
collaborator who lists sessions and reads only the ones you share.

```sh
phux workload add-key --scope inventory@host \
  --expires-in 604800 --principal automation \
  --json --cert-stdout < ci-runner-1.csr

phux workload add-key --scope inventory@host \
  --scope observe@session:KEY \
  --expires-in 2592000 --principal human \
  --json --cert-stdout < collaborator.csr
```

`inventory` permits `phux ls`. To allow reading, add one
`--scope observe@session:KEY` per session. Copy the full 26-character
`key` from `phux ls --json`. **Avoid `observe@host`: it exposes every
terminal, including secrets.** Don't add other verbs or enroll these
clients through the full-control SSH setup.

In the JSON output, `credential_id` is the id to record (the registry stores
no label) and `certificate_chain` is the PEM for the client's
`PHUX_WORKLOAD_CERT`; its key stays in `PHUX_WORKLOAD_KEY` on the client.
Pass `--expires-in` explicitly (the default is 90 days), and issue one
certificate per runner. The client still needs a pairing token
(`phux pair --expires 30d`) and registers the host with
`phux host add NAME quic://HOST:8788 --token-file PATH --cert-fingerprint FP`.

**Rotate** with a new CSR and `--replace sha256:PREVIOUS`, passing the same
scopes and `--expires-in`. Require `replaced: true` in the output: an unknown
id is accepted with `replaced: false` and revokes nothing. The predecessor and
its live connections end at once, with no overlap.

## Share links

`phux share link` makes a [link](./remote-reference.md#share-links) that shows one
session, or one block and nothing beside it: `inventory,observe` on one
`session:KEY` or one `resource:KEY`, and it always ends. Its holder sees all of a
session, also what is opened or shared there later. Of a block they see all that it
has, with its whole history, and the names of its session and tab, but not
[the chat of an agent](#conversations-of-an-agent). They can't type,
resize, close or open anything.

Only the WebSocket listener takes such a link. It ends when its time is over, with
`phux pair revoke ID`, and with the block: when that is closed and can't be brought
back. Open views end then too. A phux from before 2.0 refuses a link to a block.

The [certificate for browsers](./remote-reference.md#a-certificate-that-browsers-trust) lets
nobody in. Who gets it is asked for no certificate, and the server then takes only a share
link or a guest's tab from them; a device's token alone is refused as ever.

## Guests in a browser

A link made with `--browser` lets one person into one block from a web page, to look or
to type. It carries a ticket that works once, within ten minutes. The page trades it for
a secret of its own, which only that tab has.

- The list of guests says what they may do: `observe`, or `observe,input`, on one
  `resource:KEY`. It is read at every dial, never from what the tab brings.
- Only the WebSocket listener takes them, and without a client certificate. QUIC, iroh
  and relays refuse them. `websocket-origins` holds.
- They come for a day at most, from the invitation on. A reload does not make it longer.
- `phux pair revoke ID` and the end of their time close an open tab too, within a
  second, also when the pairing store can't be read. When the block is closed they see nothing more, and are out for good once that
  can't be undone.
- `phux pair rotate` makes no new secret for them: invite them again.
- A tab that somebody duplicates has the same secret: both are the same guest, and end
  together.
- phux keeps only hashes, and compares them in constant time. A wrong ticket is refused
  and logged as a wrong token is, with the address it came from.

They have no certificate, so on some machines they may only look:

| The machine | A guest in a browser |
| --- | --- |
| A server in `paired` mode, as `phux pair` sets it up | may look, or type |
| An organization manages it: there is a [machine policy](#machine-policy), or [its certificates](#managed-by-an-organization) are trusted | may look |
| `PHUX_WORKLOAD_CA`, `PHUX_WORKLOAD_CA_KEY` or `PHUX_WORKLOAD_KEYS` is set | may look |
| The machine policy has `allow-browser-guests-type = true` | may look, or type |

A link to type is refused there when you make it, and one from before at the next dial.

## Web pages

A grant on a session, a computer or everything includes no web pages. Name them:
`observe@page` to watch, `input@page` to type and click, `create@page` to open one.
Append `:HOST` for those on another computer, or name one block with
`@resource:KEY`. A refusal says which permission is missing.
[More on pages](./authority.md).

## Held actions

A key whose scope marks a verb with `?` has those actions held by the server
until someone approves or denies them:

| Scope | Holds |
| --- | --- |
| `?signal@SEL` | Killing panes, signals, and forced detaches |
| `?terminate@SEL` | Ending or removing a session, even undoably; ending a pane by `RESOURCE_TERMINATE` |
| `?input@page`, `?input@page:HOST` | Typing, clicking, pasting and copying in web pages |

```text
key sends ?verb ──► server holds ──► phux approvals (or Inbox / push)
                                       │ approve: recheck grant, run once as requester
                                       └ deny, or expire at approval TTL: never runs
```

```sh
phux approvals
phux approve ID
phux deny ID
```

`phux approvals` may summarize a request as “Close 4 panes”. Before
approving, check the exact method, signal and targets in `phux approve ID`
or `phux approvals --json`. You always see all of what is sent or run, also
the values that a command finds in its environment, which only you are shown:
the session, the logs and the audit log have no more than the names. A request
with more than 4096 bytes to read is refused, so put a long command in a script
file. Data that can't be shown as text is refused too. Of a document, or a page
that was given as HTML, you see its name and how much an earlier run left in it.

Only the verbs above support holds. An unrestricted grant for the same
action and target takes precedence. You need that permission to decide,
or access to the owner socket, which bypasses holds. The server rechecks
the requester's grant at approval. Unanswered requests expire after
`defaults.approval-ttl-secs`. A phone with
[background push](./protocol-files.md#background-push) can decide from the
notification.

## Audit log

The server keeps a signed, hash-chained, append-only record of connections,
authorization decisions, approvals, credential changes, file transfer chunks,
forwarded connections, forward listeners and ssh-agent signatures, input
leases, clipboard reads, and links panes asked to open (host only). It lives
in `audit/` in the [state directory](./reference/files.md#state), rotating at
64 MiB with four old files kept.

**Never recorded:** terminal output, keystrokes, paste payloads, clipboard
text, file contents, pairing tokens. Authorized keystrokes and resizes are
not recorded; taking input is, once, as `input.lease`.

```sh
phux audit tail -n 100 -f
phux audit tail --since-seq 4000 --json
phux audit verify          # exits 1 at the first bad record
```

Both read the files directly, with no server running. `verify` checks
sequence gaps, each `prev` link, each `hash`, and each signature against
`audit-key.pub`; copy that file elsewhere to check against a key the host
cannot quietly replace.

Each line is a `phux.audit/v1` record. `hash` is lowercase hex SHA-256 of the
record without `hash` and `sig`, as compact JSON with keys sorted at every
level and strings escaped as serde_json does. `prev` is the previous record's
hash (64 zeros first). `sig` is padded base64 ed25519 over the 32 raw hash
bytes. A failed write never fails a command; `phux logs --server`
has `audit record not written` and why. A second server on the same state
directory runs without a log rather than fork the chain.

Classes:

- `security`: `connection.refused`, `command.refused`, `approval.held`,
  `approval.decided`, `credential.added`, and `credential.removed`.
- `change`: state-changing commands (2.0: `APPLY` and what it did), file
  transfer chunks (`file.get`, `file.put`), input leases, port and ssh-agent
  forwards, clipboard reads, `open_url`, and non-local or delegated connections.
- `read`: read-only queries (`GET_*`, `ARRANGEMENT_GET`, `MIRROR_PROVIDE`,
  `DESCRIBE_API`, `PRIVACY_STATUS`, `HOST_CHECKLIST`, `FORWARD_LIST`,
  `SEARCH`; 2.0: `*_READ`, `RESOLVE`, `SUBSCRIBE`, `VIEW_OPEN`) and
  local owner `connection.open`/`connection.close`.

By default (`[audit] reads = "summary"`), `read` records from the local owner
(`transport: "local"` with no workload credential or delegation) are folded
in memory per `(client, action, target)` and written once per minute (and on
server shutdown) as a signed, hash-chained `command.summary` record whose
`detail` carries `client`, `count`, `first_ts`, and `last_ts`. Every
`security` and `change` record, and every read over QUIC, WebSocket, SSH, or
a workload/delegated identity, is still written one record per decision. With
`[audit] reads = "full"` in `config.toml`, or `audit-reads = "full"` in
`/etc/phux/policy.toml`, each local read and connection is a record of its own.

## Program resume

Off unless `[restore] program-resume` is true. A program that knows the
pane's `OSC7577_TOKEN` can report a command. phux checks a SHA-256 of the
report and that token, a 60-second limit, and that the named owner is the
foreground process leader and a same-uid direct child of the pane's shell.
A command allowlist trusts its arguments too: do not list a shell or a
command you would not trust with arbitrary arguments. Text from `cat`,
`tail -f`, `ssh`, or `less` does not know the token, so a planted report is
ignored.

The token exists only in the first process's environment and, across
`phux upgrade`, in the upgrade handoff. It is not metadata, `--json`, or a
log line. The command itself is stored with the pane and shown, escaped, by
`phux ls -l` and `phux restore --dry-run`. Treat that command like a shell
startup file: it can name files you had open. A trusted record also keeps
the reporter's `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `OPENCODE_CONFIG`, plus
the variables `[restore] program-env` lists; none is shown, and no other
variable is read. Do not list one that holds a secret.

Nothing runs unless `[[restore.trust]]` lists the program; there are no
built-in entries. phux never resumes one when it is running as root. A record
that is untrusted, or whose directory is gone, starts a shell. A resume that
was already tried is not tried again. The legacy OSC 7501 `resume=` token is
still unauthenticated; new programs should use OSC 7577.

## Kept scrollback

Off by default. With [`[restore] scrollback`](./recovery.md#kept-scrollback)
the server writes what each pane last printed to disk, and that can hold
secrets. `scrollback/` beside the server's [store](./reference/files.md#state)
(0700, one 0600 file per pane) holds the last lines of each pane's main screen,
as text and colors.

- The files are not encrypted; use full-disk encryption. Your own backups of
  the state directory include them; phux's reports, archives and logs do not.
- A pane's file is deleted within a second of the pane being killed, closed
  or removed, and at the next server start after a crash. A process that
  exits in a pane that stays keeps its file.
- `scrollback-exclude` keeps a session, a pane (by its `phux rename` name) or
  a program out. Moving or renaming a pane into it deletes its file.
- `scrollback = 0` deletes every file when the server next starts.
- Clearing a pane's history (`CSI 3 J`) clears its file a few seconds later.
- The text is stripped of everything but colors when written and again when
  read, and goes only into the pane's history: never to a program, agent
  detection, or `phux wait` on the screen.

## Secrets

phux hands no secrets to programs. Use the command of your password manager in
the pane, such as `op run`.

For SSH keys use [an agent](./ssh.md#keys-in-an-agent).

## Conversations of an agent

A pane of OpenCode can be [shown as a chat](./opencode.md#flip-between-the-terminal-and-a-chat).
That shows more than its terminal does: older messages, what the agent thought, and what
its tools printed, also from before the pane was there. So:

- **Reading it needs `observe` and `input`** on the pane and on its conversation. Who may
  only look, such as the holder of a [share link](#share-links), sees the terminal and no
  chat. Nor has a guest who was let into that one pane.
- **Writing and stopping need `input` on both.** They are refused while another client
  holds the keyboard of the pane, and so are answers to its questions.
- An answer needs what any other does.
- Before each message phux looks again: the pane has to show that very conversation, and
  OpenCode has to be the program in front. A shell is never sent one.

OpenCode's server has a password that is full control of it. phux reads it from the file
that OpenCode keeps for its user, uses it on this machine alone, and puts it in no
message, log or audit record. The audit log has that something
was said and how long it was, not what. phux stores no conversation.

## Agent provider endpoints

Only a 1.x server answers this. One of 2.0 [talks with the agent itself](#conversations-of-an-agent).

[`AGENT_SESSION_ENDPOINT`](./protocol-files.md#agent-provider-endpoints)
hands a client the URL and password of an agent's own server, such as
OpenCode's background service. That password is full control of the agent: it
can read every conversation the service holds, prompt any session, and run
tools as the server's user. Therefore:

- The gate is `INPUT` on the session's parent pane and `INPUT` on the server.
  Typing into the pane already lets a caller drive the agent, and reaching
  the port needs a forward, which is `INPUT` on the server. The answer gives
  no caller more than those two grants already do. A delegated agent key and
  a key scoped to sessions or panes hold no server `INPUT` and are refused. A
  paired device with full control holds it and may ask, exactly as it may
  open forwards. A satellite session is refused: the hub cannot judge the
  satellite's pane.
- A remote caller on a server with `[forward] tcp = false` is refused
  `forward_disabled`; the owner socket is not.
- The server reads only the file the provider's manifest names, under the
  pane program's own `HOME` and directory variables, and only if it is a
  regular file it owns that no other user can write. It returns only a
  loopback `http://` URL whose registered process is alive and whose port
  accepts. Override manifests in `~/.config/phux/agent-rules/` can name
  endpoint files too: they are the same user's files, so they grant nothing
  new.
- The password is never logged, traced, or audited. Its type redacts it in
  `Debug`, zeroes it when dropped, and wire fixtures hold a placeholder. A
  refusal is logged at debug level by code only. `phux doctor`, crash reports,
  and recordings never see it. A client should hold it only as long as needed.

Programs running as the server's user can read the same file directly; the
request adds nothing for them. It exists for remote clients.

## Managed by an organization

An organization's control plane can manage a host's credentials instead of
pairing each device:

```sh
phux workload sync-managed --org acme credentials.json
```

The document format is in the
[CLI reference](./reference/cli.md#phux-workload-sync-managed). It replaces
everything that organization managed before and never touches other
credentials; a dropped credential's connections end. A certificate that does
not chain to a listed root refuses the whole document. A managed credential
connects without a pairing token, so the registry is the only authority: a
certificate under the root with no registry entry is refused. Feed it only
documents from a control plane you trust. `phux workload list` shows each
credential's owner and organization.

## Machine policy

An administrator can turn features off for every user of a machine in
`/etc/phux/policy.toml` or, on macOS, a configuration profile: remote access,
pairing, relays, forwarding, sharing, update checks,
WebSocket origins, audit read logging, and network/transport rules. Root must
own it, no user config or flag overrides it, and a policy that cannot be
trusted locks everything. `phux policy` shows it. The keys, sample profile and
refusals are in [Machine policy](./machine-policy.md).

## Plugin UI scripts

A plugin's `[ui]` scripts (a lab in the desktop app) run inside the app in a
confined JavaScript engine with no files, network, processes or `eval`, and
gain no authority. They read only the pane facts the sidebar already shows;
may ask the app to show a pane, run one of the plugin's own `[[actions]]`, or
open their own panel only when you press something they drew; may keep a small
store of their own in the app's preferences (`storage`, capped and separate per
plugin); and never hold the server connection or a token. Nothing runs until
you allow the exact capabilities a plugin asks for; an installed plugin asks
again whenever its scripts change.
