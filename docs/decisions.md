---
group: internals
order: 1
---

# Decisions

These decisions explain the constraints behind the code.

When changing a decision, update its tests and documentation.
[Historical decisions](./architecture.md#historical-decisions)

## Process and runtime

- One server per user per profile on one current-thread runtime; a Terminal is
  a `LocalSet` task owning its `!Send` libghostty terminal.
- Hot upgrades re-exec and re-adopt live PTYs; cold restarts, crashes, and
  reboots do not preserve PTYs. Records are not process recovery.
- The upgrade blob is a format: the candidate parses the staged blob before
  exec, and every released shape stays in an append-only frozen fixture (a
  failed resume kills every pane).
- Exit is a facet; close is a purge. `Remove` drops a resource on exit,
  `Retain` keeps the result until purge/expiry ([organization](./organization.md)).
- Events are journaled and resumable: a reconnecting watcher gets missed
  events or a gap marker, never silence.
- A detached process group is signalled only while its recorded leader still
  matches, never by a reused PID.
- Upgrade rebuilds resources in `KIND_ORDER`, parent kind first.
- Session `ATTACH` never replaces committed `AgentSession` history with an
  unsolicited full cut.
- Close is planned before commit: tab-lock checks run on the plan including
  bound descendants under the state lock; children close before parents
  ([close intents](./organization.md#close-intents)).

## Wire

- A [network plugin](./network-plugins.md) owns DNS/TCP establishment: a
  private Unix datagram carries a connected descriptor in one message, so
  cancellation cannot split a frame and no callback port or long-lived copy
  task is needed. phux retains TLS, pairing, and admissions; a configured route
  never falls back to a direct socket.
- Each kind declares stream and spawn contracts in its `KindSpec` row. A
  connection with no Terminal profile stays admitted; binding a Terminal
  stream is refused `CODEC_UNAVAILABLE`. Kind-owned facts reject unsupported
  stream/input operations; a wrong-kind frame is refused and the connection
  stays.
- Any 1.x client works with any 1.x server. New behavior is a feature bit or
  skippable field; unknown requests get `UNSUPPORTED` and the connection stays
  ([compatibility](./compatibility.md)).
- `phux-protocol::kinds` is the one table for discovery and authorization;
  anything unnamed is denied.
- `docs/spec/wire-schema.json` is generated from the codec; the code is the
  specification. `phux-core` and `phux-protocol` stay independent; the server
  bridges them.
- File transfer rides the command envelope, never PTY input. `PUT_FILE` writes
  only into a server-chosen sandbox; a file read is `INPUT` on the server
  because an input holder can already read the file
  ([files](./protocol-files.md)).
- Checkout methods are typed requests keyed by a Terminal and resolved from
  its cwd; they need `INPUT` on that Terminal and never name a host path.
- TCP forwarding goes through the phux connection (no new port or stream
  type), needs `INPUT` on the server, dials only loopback plus `[forward]
  allow`, and never resolves a client's name ([ssh](./ssh.md)).
- The server is the registry of forward listeners, so any client lists/stops
  any other's. Reverse forwards listen only on server loopback; each accepted
  connection is an ordinary forward using the `-L` slots/limits/reaper.
  Listing is `INVENTORY` on the server (ports and client names, never bytes);
  stopping a listener ends accepting, not existing connections.
- ssh-agent forwarding brokers only key listings and signatures; nothing can
  add/remove/lock keys. Both sides opt in (`[forward] agent`; host
  `forward-agent` or `phux forward --agent`). Attached clients ask before each
  signature, default no, no "always allow"; only `phux forward --agent --yes`
  signs unasked. The newest serving connection answers; one before takes over.
  A named pane is a hint, never authorization.
- Links open on a client through a typed request, not an escape sequence, and
  reach only the client typing in the pane. That client always asks naming
  machine, pane, and whole `http(s)` link; declining is default and the answer
  to 60 s silence, typing cannot accept, no host is remembered. A sign-in's
  loopback port is never forwarded with it ([ssh](./ssh.md#opening-links)).
- Slot tabs are trailing fields on the leaf record, not a new kind, which
  would break older clients' arrangement reads and older servers' store loads
  ([slot tabs](./organization.md#slot-tabs)).

## Public operations

- [Terminal creation](./scripting.md) commits membership, arrangement entry,
  and launch intent together; OS execution follows and can fail separately.
- A retry identity has a bounded retained receipt, not exactly-once promise; a
  missing/expired receipt leaves the outcome unknown, never permission to start
  again.
- Public JSON describes workflows, not transport tags. No generic invoke
  framework and no second listener.

## Clients

- `phux-client-core` is sans-IO. `phux-client-runtime`
  owns client orchestration.
- Pane interiors are libghostty's; chrome is the client's. They never paint
  the same cell.

## Agents and authority

- The server derives agent state: a host lifecycle stream outranks detection;
  an occupant-bounded declaration outranks both.
- Agent panes are named after their kind, unique on the server (`opencode`,
  `opencode-2`); a name never moves to another pane. A chosen name is stored
  as written; a shared one is ambiguous, never guessed.
- The owner socket has full same-UID authority, also for an agent in a
  pane. Remote consumers need scoped mTLS plus bearer admission
  ([remote](./remote.md)).
- Clients pin the server's CA at pairing and never learn one from a
  connection. Enrollment tickets are single-use.
- An organization-managed workload credential is admitted by the host's
  registry entry; the CA only lets the certificate verify.
- Humans outrank agents on input leases. Scoped grants can be held for
  approval; the owner never is.
- A pane's input lease with a TTL belongs to the taker's principal and
  outlives its connection, so a one-shot `phux take --ttl` holds. Without a
  TTL, and on a document, it is the connection's and ends with it.
- Plan usage is a plugin writing Global metadata key `phux.usage/v1`, not a
  wire verb: last-writer-wins host facts belong in metadata.
- A program can hand phux a resume token (OSC 7501 `resume=`) but never a
  command. Relaunch runs only argv in `[[restore.program]]`, token as whole
  arguments and no shell, because any pane writer can set it ([program
  protocol](./program-protocol.md)).
- Scrollback reaches disk only by opt-in (`[restore] scrollback`) because it
  holds secrets. Files are owner-only, not encrypted (revisit only with
  platform key stores), named by resource key, kept beside the organization
  store that owns those keys, and ended with the record. A file is untrusted
  input, reduced to text and SGR both ways; restored lines go to history under
  a blank screen so screen-reading rules do not treat them as new output.
  Alternate screens are never kept
  ([security](./security.md#kept-scrollback)).
- One keeper writes each work store; shared work has one home store.
  A delegated credential, which 2.0 has none of yet, may not mint another
  ([substrate](./substrate.md)).
- Lua (`phux-lua`) is the one embedded scripting runtime for Rex-compatible
  configuration, plugins, and scripts; other logic lives in scripts that call
  `phux`. Plugin actions stay external (`stdio-v1` JSON lines for interactive
  actions); there is no general in-process plugin host. Lua runs under its own
  runtime and limits ([lua](./lua.md)).

## Core or plugin

- phux holds, shows and guards tiles of any kind. Core and the server take a
  feature only when that needs it, or when every client must agree on it.
- What one person likes (an effect, a sound, a phrase to say), what one tool
  or agent needs, and any way of working with agents is a
  [plugin](./plugins.md), also when a first version in core would be shorter.
- When a plugin cannot do it, the change to phux is the general hook that it
  lacks, and the feature is the first plugin that uses the hook.
- A new desktop setting, and plugin code compiled into `phux`, fail
  `tools/src/policy/core-or-plugin.test.ts` until somebody decides on them.

## Not doing

- No homegrown selection, extraction, or image-placement engine (that belongs
  to libghostty); phux owns only search policy over loaded history.
- No homegrown crypto: TLS, SSH, and Unix permissions.
- No second peer-to-peer transport: QUIC/WebSocket, ssh, and the
  ciphertext-only relay avoid VPNs and open ports; another adds a second trust
  model to every client.
- No tmux behavior "for compatibility" where phux has a reason to differ.
- No native Windows desktop client. Windows runs CLI, server, and TUI in WSL 2
  in Windows Terminal; a Windows app would be a third desktop platform.

## Release

- Release Please versions from conventional commits. Checksums are minisign
  signed and the installer verifies them.
- Generated reference pages are byte-pinned by a test; hand edits fail CI.
