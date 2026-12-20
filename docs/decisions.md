---
group: internals
order: 1
---

# Decisions

The constraints the code keeps, each with the reason a contributor would
otherwise break it. Changing one takes an explicit decision with updated tests
and docs, not a quiet rewrite. Retired records are
[archived](./architecture.md#historical-decisions).

## Process and runtime

- One server per user per profile on one current-thread runtime; a Terminal
  is a `LocalSet` task owning its `!Send` libghostty terminal.
- Hot upgrades re-exec and re-adopt live PTYs. Cold restarts, crashes and
  reboots do not preserve PTYs, and records are not process recovery.
- The upgrade blob is a format. The candidate binary must parse the staged
  blob before the running server execs into it, and every released shape stays
  in an append-only frozen fixture, because a failed resume kills every pane.
- Exit is a facet; close is a purge. `Remove` drops a resource on exit,
  `Retain` keeps the result until purge or expiry
  ([organization](./organization.md)).
- Events are journaled and resumable: a reconnecting watcher gets what it
  missed or a gap marker, never silence.
- A detached process group is signalled only while its recorded leader
  still matches, never by a reused PID.
- The host upgrade owner rebuilds resources in `KIND_ORDER`, so a parent's
  kind comes first.
- A session `ATTACH` never replaces committed `AgentSession` history with an
  unsolicited full cut.
- A close is planned before it commits. Tab-lock checks run on the plan,
  including bound descendants, under the same state lock; children close
  before their parents ([close intents](./organization.md#close-intents)).

## Wire

- A [network plugin](./network-plugins.md) owns DNS and TCP establishment.
  A private Unix datagram carries a connected descriptor in one message,
  so cancellation cannot split a frame and no public callback port or
  long-lived copy task is needed. phux retains TLS, pairing and admissions.
  A configured route never falls back to a direct socket.

- Each kind declares its stream contract and spawn rule in its `KindSpec`
  catalog row. A connection that negotiates no Terminal profile is still
  admitted; binding a Terminal stream is refused with `CODEC_UNAVAILABLE`.
- Kind-owned frame facts reject unsupported stream/input operations; the host
  routes admitted operations without lending apps generic server state.
  A wrong-kind frame is refused and the connection stays.
- Any 1.x client works with any 1.x server. New behavior ships as a feature
  bit or a skippable field; unknown requests get `UNSUPPORTED` and the
  connection stays ([compatibility](./compatibility.md)).
- The kind catalog in `phux-protocol::kinds` is the one table for discovery
  and authorization; anything it does not name is denied.
- `docs/spec/wire-schema.json` is generated from the codec; the code is the
  specification.
- `phux-core` and `phux-protocol` stay independent; the server bridges them.
- File transfer rides the command envelope, never PTY input. `PUT_FILE` writes
  only into a server-chosen sandbox, because a client-named write is an
  execution surface. `GET_FILE` is classified `INPUT` on the server, because
  an input holder can already `cat` the file ([files](./protocol-files.md)).
- Checkout methods are typed requests keyed by a Terminal and resolved from
  its working directory; they need `INPUT` on that Terminal, which can
  already run `git` there. A client never names a host path.
- TCP forwarding goes through the phux connection, never a new port or
  stream type, and needs `INPUT` on the server. Forwarding dials
  only loopback plus `[forward] allow` targets and never resolves a client's
  name ([ssh](./ssh.md)).
- The server is the registry of forward listeners, so any client lists and
  stops any other's. A reverse forward listens only on the server's loopback,
  and each accepted connection is an ordinary forward of the listening
  client, so its slots, limits and reaper are the `-L` ones. Listing is
  `INVENTORY` on the server: it shows ports and client names, never bytes.
  Stopping a server listener ends its accepting, not the connections it took.
- ssh-agent forwarding brokers only key listings and signatures, so nothing
  can add, remove or lock keys. Both sides opt in (`[forward] agent`; the
  host's `forward-agent`, or `phux forward --agent`). Attached clients always
  ask before each signature, default to no, and have no "always allow"; only
  `phux forward --agent --yes` signs unasked. The newest serving connection
  answers and the one before it takes over. The pane a question names is a
  hint for the person, never an authorization.
- A pane opens a link on a client through a typed request, not an escape
  sequence: printed bytes must never raise a prompt, nor every viewer see it.
  It reaches only the client typing in the pane. That client always asks,
  naming the machine, the pane and the whole `http(s)` link; declining is the
  default and the answer to 60 s of silence, typing cannot accept, and no
  host is remembered. A sign-in's loopback port is never forwarded with it.
  Printing and copying the link, the whole feature until #2973, is the
  fallback ([ssh](./ssh.md#opening-links)).
- Slot tabs are trailing fields on the leaf record, not a new node kind,
  because a new kind would break older clients' arrangement reads and older
  servers' store loads ([slot tabs](./organization.md#slot-tabs)).

## Public operations

- [Terminal creation](./scripting.md) commits membership, arrangement entry
  and launch intent together; OS execution follows and can fail separately.
- A retry identity has a bounded retained receipt, not an exactly-once
  promise. A missing or expired receipt leaves the outcome unknown; never
  infer that it is safe to start again.
- Public JSON describes workflows, not transport tags. There is no generic
  invoke framework and no second listener.

## Clients

- `phux-client-core` is sans-IO and compiles to wasm. `phux-client-runtime`
  is where client orchestration lives. `phux-client-ffi` is the one binding
  crate.
- Pane interiors are libghostty's; chrome is the client's. They never paint
  the same cell.

## Agents and authority

- The server derives agent state. A host lifecycle stream outranks the
  detector; an occupant-bounded declaration outranks both.
- The server names agent panes after their kind, unique on the server
  (`opencode`, `opencode-2`), and a name never moves to another pane. A
  chosen name is stored as written; a shared one is ambiguous, never guessed.
- The owner socket has full same-UID authority; delegated sockets only narrow
  it. Remote consumers need scoped mTLS plus bearer admission
  ([remote](./remote.md)).
- Clients pin the server's CA at pairing and never learn one from a
  connection. Enrollment tickets are single-use.
- An organization-managed workload credential is admitted by the host's
  registry entry; the CA only lets the certificate verify.
- Humans outrank agents on input leases. Scoped grants can be held for
  approval; the owner never is.
- Plan usage is a plugin writing the Global metadata key `phux.usage/v1`, not
  a wire verb: last-writer-wins host facts belong in metadata.
- A program can hand phux a resume token (OSC 7501 `resume=`) but never a
  command. A relaunch runs only the argv in `[[restore.program]]`, with the
  token as whole arguments and no shell, because any pane writer can set it
  ([program protocol](./program-protocol.md)).
- Scrollback reaches disk only by opt-in (`[restore] scrollback`), because it
  holds secrets. The files are owner-only and not encrypted: a key the server
  can use with nobody present protects little that full-disk encryption does
  not, so revisit only with platform key stores. They are named by resource
  key, live beside the organization store that owns those keys (two servers
  of one profile must not sweep each other's), and end with the record. A
  file is untrusted input, reduced to text and SGR both ways. Restored lines
  go to history under a blank screen, so no rule that reads the screen takes
  them for new output. Alternate screens are never kept
  ([security](./security.md#kept-scrollback)).
- One keeper writes each work store, and shared work has one home store.
  Delegated credentials cannot mint ([substrate](./substrate.md)).

## Not doing

- No embedded scripting language: logic lives in scripts that call `phux`.
- No in-process plugin host: plugins are external processes.
- No homegrown selection or search beyond find-in-scrollback; that belongs to
  libghostty.
- No homegrown crypto: TLS, SSH and Unix permissions.
- No second peer-to-peer transport. Direct QUIC/WebSocket, ssh and the
  ciphertext-only relay already avoid VPNs and open ports; another would add a
  second trust model to every client.
- No tmux behavior "for compatibility" where phux has a reason to differ.
- No native Windows desktop client. Windows runs the CLI, server and TUI
  inside WSL 2 in Windows Terminal; the desktop app does not build for Windows, so a
  Windows app would be a third desktop platform to keep working (#3230).

## Release

- Release Please versions from conventional commits. Checksums are minisign
  signed and the installer verifies them.
- Generated reference pages are byte-pinned by a test; hand edits fail CI.
