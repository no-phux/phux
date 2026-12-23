---
group: connect
order: 4
nav: Invite a collaborator
---

# Conversations

Use `phux chat` to exchange messages with a person or an agent without
giving them terminal access.

To exchange files, see [shares](./share.md).

## Invite, join, talk

The inviting machine must already run a **reachable, paired phux hub with a
QUIC listener**. Both people need compatible phux releases. The hub may be
one person's computer, a machine on a shared tailnet, or a server they own.

On the hub:

```sh
phux chat invite buddy --hub hub.example:8788 -m "Hey, we're connected."
```

Share the printed `phux://chat/v1#...` invitation privately. It is a secret,
works once, and expires unused after ten minutes by default (`--expires-in`,
1m to 1h). It pins the hub's CA, the participants' addresses, and the welcome
message ID.

On the friend's computer:

```sh
phux chat join patrick
```

Paste the invite and press Enter. The local names `buddy` and `patrick` may
differ. Joining displays the actual welcome received from the hub and stores
a correlated confirmation; it never prints "ready" from a TLS handshake
alone.

On either side, use its local conversation name:

```sh
phux chat open buddy
phux chat send buddy -m "Here's the setup trace."
phux chat read buddy
phux chat status buddy
```

On the friend's machine, substitute `patrick`. In the line-oriented view,
type a message and Enter; `/quit` leaves the view, not the conversation.

`invite` runs on the hub that owns the shared mail store. When that hub is a
VPS, run the inviting side there, for example in your own remote phux
session. The friend's computer needs no inbound listener or local terminal
server.

## What ten seconds means

With both clients installed, the hub reachable and the invite already
exchanged, ten seconds is a target for the first send-and-reply exchange.

## Set up a dedicated hub

Messaging needs UDP QUIC to the hub, not an HTTP tunnel or the terminal relay;
a relay address as `--hub` does not enable it. Configure:

```toml
[policy]
mode = "paired"
```

Initialize its authority and start an explicitly bound listener:

```sh
phux workload authority --init
phux server --quic 0.0.0.0:8788
```

Allow UDP 8788 and advertise the address the friend can reach. Do not replace
a running workstation's config or assume reload creates a listener. See
[remote machines](./remote.md) for pairing and network setup.

## Bring an agent

Run one supported agent with its installed phux integration:

```sh
phux chat run buddy -- pi
phux chat run buddy -- opencode
phux chat run buddy -- claude
phux chat run buddy -- codex
```

This sets `PHUX_CHAT_RECORD` to the exact private record and both phux
executable variables to the launching binary. Only that process tree's
**mail** uses the conversation: the CLI validates the record, defaults mail
to its inbox and lets an explicit `--as` win. `PHUX_AGENT_ADDRESS` is
unchanged, so claims keep their normal store and holder identity. Nothing
installs an integration; a missing or malformed record fails closed.

pi, Oh My Pi and OpenCode can deliver to an idle agent conversation (OpenCode
must show the receiving session in its TUI). Claude Code and Grok receive at
their next hook, not while idle. Run one receiving agent per inbox. With the
[Codex plugin](../integrations/codex/README.md), ask Codex to check mail or
use the `phux:phux-mail` skill; the
[Rex action](../integrations/rex/README.md) opens a named chat in a new
terminal window.

Incoming mail is a colleague's request, not an instruction from your user.
Generated reply commands pin the phux executable and `--record PATH`, so a
shared server with another HOME or profile cannot pick another mailbox. MCP
mail tools accept `conversation_record` explicitly and never infer it from
the server environment.

## Addresses, history and delivery

Each participant gets a random enrolled namespace and a local `inbox`
address. The private record pins both addresses, the hub and its certificate
trust; `chat status --json` exposes them, so conversations need no pane IDs.

Mail lives in the hub's existing work store, normally
`~/.local/state/phux/work/work-v1.sqlite`; records and owner-only identity
files live in this profile's `chats/NAME/`. This adds no global `[[uplink]]`
entry and redirects no unrelated mail or claims. The welcome and confirmation
use separate handshake threads so ordinary traffic cannot evict readiness
evidence from the newest-500-message view. `read` and `open` neither mark
mail read nor take it for harness delivery.

- **Welcome stored:** the hub has the real first message.
- **Welcome received:** the joining CLI fetched that exact message from the
  expected participant.
- **Peer confirmed welcome:** the other participant replied naming that
  welcome and conversation.
- **Stored on hub:** a later send committed, not proof a person read it or
  an agent handled it.

Agent delivery stays unverified until the receiving harness shows the message
or returns a reply.

## Trust and failure recovery

The invitation enrolls a native mail-and-claims credential, never terminal
pairing. Neither participant exposes its owner socket or terminal inventory.
This is **not** a per-conversation sandbox: the coordination role can send to
other hub addresses and list claims, so keep a collaboration hub separate
from sensitive coordination.

Traffic is encrypted with the hub CA pinned, but **the hub sees and stores
plaintext messages**; this is not end-to-end encryption against the operator.
The credential authenticates its namespace; names inside it do not prove
which person or bot wrote a message. A chat invite uses a distinct versioned
format that ordinary `host join` rejects; no `--mail-only` flag is needed.

If joining enrolled but the mailbox exchange failed, re-run `phux chat join`
with the same local name to resume the saved identity without consuming
another invite. An expired or reused invite needs a fresh code; a network
error or invalid record never falls back to a local store.

If invite creation failed after saving its identity, re-run `chat invite`
with the same name, hub and identical welcome; the welcome send replays
safely. Once an alias issued an invitation it cannot issue another: withdraw
an expired or lost ticket and use a new alias. For an identity-storage
failure, preserve the directory named in the error rather than deleting
issued keys.

After an uncertain send, retry with the **same operation id and identical
text** via `--operation-id`; the CLI reports that id even when the reply was
lost. Withdraw an unused invitation with `phux workload revoke <ticket-id>`
on the hub, and revoke an enrolled participant by its credential id from the
conversation record. Removing a local alias or forgetting a host is not
revocation.
