---
group: connect
order: 0
nav: Remote access
---

# Remote machines

Choose a route from the client to the computer running your programs:

- **One SSH visit:** `phux attach --ssh me@mini` needs no pairing.
- **Regular access:** [add the machine](#adding-a-machine) over SSH once,
  then connect directly over QUIC (UDP 8788 by default).
- **Private network:** [discover hosts on Tailscale](#machines-on-your-tailnet).
  Check that the tailnet policy permits the connection.
- **Phone:** [pair the mobile app](./clients.md#phones). Direct enrollment needs
  reachable QUIC. An enrolled client can also use secure WebSockets
  (WSS over TCP) when the server advertises a WSS listener.
- **No inbound route:** use a [relay](#relays) or [iroh](#direct-device-connections).

For messages alone, [invite a collaborator](./chat.md) without granting
terminal access. For a computer you control, replace `me@mini` with its SSH login:

```sh
phux host add me@mini --install
phux doctor --remote mini
phux attach mini
```

**Access to a phux server is access to everything it can do**, including
starting programs as its user. A server listens only on its local socket
until you set it up for remote use. [Security](./security.md) covers scopes,
held actions, and the audit log.

## Adding a machine

`phux host add me@mini` works over `ssh me@mini`. It checks that phux is
there (`--install` installs or updates it on your release channel),
installs a service so the server survives reboots, sets
`[policy] mode = "paired"`, opens a QUIC listener on UDP 8788, enrolls a
client certificate and token for this machine, and saves the entry as
`mini`. Run it again whenever the host stops answering: it checks the setup
and repairs what broke.

A server already running there opens its listener in place, with its panes
kept. If it can't (another program has the port), the machine is left as it
was: pass `--quic-port` to pick another.

SSH signs in once for every step ([SSH](./ssh.md)). If a non-interactive
shell can't find phux on the host (some Homebrew or Nix installs), pass
`--remote-phux /opt/homebrew/bin/phux`; the entry remembers it. Every flag is
in the [CLI reference](./reference/cli.md#phux-host-add).

A second server on the same machine at another port is another host:
`phux host add mini:9788` next to `mini` saves `mini-9788` and leaves `mini`
alone. `phux attach mini-9788` and `--remote mini:9788` reach it; pass
`--name` to pick the name yourself.

### Machines on your tailnet

```sh
phux host discover            # Mac and Linux machines on your tailnet
phux host discover --login    # sign in to or reconnect Tailscale first
phux host add mini.tail1234.ts.net --name mini --install
```

Check the SSH host key on first use. In the desktop app, use **Add a host**.
For access without pairing, see [Who can connect](#who-can-connect).

## Using a machine

```sh
phux attach mini                 # QUIC straight to the server
phux ls --all                    # sessions here and on every registered machine
phux new --remote mini scratch   # create a session there
phux host ls
```

Session commands (`ls`, `new`, `kill`, `rename`, `detach`, `upload`,
`download`, `cp`, `whoami`, `forward`) take `--remote NAME`. Pane commands
act on their own server; to script another machine's panes, run phux there
over SSH or [link the machines](#linking-machines). Several clients can
attach to one remote session at once.

## Moving files

To send a file to the `scratch` session on `mini`, run this on your laptop:

```sh
phux upload --remote mini scratch ./notes.md
```

The command prints the destination path and leaves the pane's input alone.
To copy it back, substitute that absolute path below. Choose a fresh local
filename; the default protects existing files.

```sh
phux download --remote mini /absolute/path/to/notes.md ./returned.md
```

`phux cp [HOST:]SRC HOST:` copies one file from a host the hub can read to
another host. `SRC` is an absolute path on the hub, or `HOST:/absolute/path`
on a satellite. The destination is `HOST:` and has no path. The file lands
in that host's upload sandbox: the server chooses the directory and the
name, and the command prints the path. A live terminal on the destination
host selects the host. Pass `--pane` to name one. With no live terminal the
command fails with `no live terminal on HOST; open one or pass --pane`.

The copy runs on the client. It reads with `GET_FILE` and writes with
`PUT_FILE`, and it publishes the file only when the source SHA-256 matches
the digest the destination verified.

## Who can connect

`[policy] mode` sets the default admission rules:

| Mode | Lets in |
| --- | --- |
| unset or `local` | The local socket only. A configured network listener or relay makes the server refuse to start. |
| `paired` | The local socket, plus network connections with an enrolled client certificate and a token. |

Under `paired`, only the default profile automatically listens on the
private network address it detects (Tailscale or `PHUX_OVERLAY_ADDRS`).
It tries TCP 8787 for WSS and UDP 8788 for QUIC. Configuring an address
for one transport leaves the other automatic. Set `PHUX_NO_AUTO_LISTEN`
in the server's environment to use only the listeners you configure.

An administrator can lock remote access off for every user of a machine
([machine policy](./machine-policy.md)).

At pairing, the client pins the server's certificate authority and checks
it on every connection. A token alone never grants access. `phux host add`
certificates last 90 days. `phux doctor` warns two weeks before expiry;
`phux host renew mini` replaces the certificate.

Two exceptions in `paired` mode:

- [Organization-managed credentials](./security.md#managed-by-an-organization)
  use a registered certificate without a pairing token.
- If you enable [tailnet owner access](./config.md#tailnet-owner-devices),
  your own Tailscale devices can connect over QUIC without either.

Network connections, including both relay hops, prefer X25519MLKEM768.
Peers without that support fall back to X25519.

## Who can do what

**A machine added with `phux host add` can do everything you can on that
server**, including typing into panes. Add only machines you control.
**The local socket gives full access to any program running as the same
user.** Narrower keys, read-only keys, and grants for mirrored pages,
windows, and displays are in [Security](./security.md#scopes).

## Attaching over SSH

`phux attach --ssh me@box` needs no pairing and no service
([SSH](./ssh.md#attaching-over-ssh)).

## Pairing with a link

On the server, run `phux doctor` to check remote reachability. If policy
is unset and you intend to allow remote devices, `phux pair --enable`
sets paired mode, restarts the server with panes kept and attempts to
pair. It leaves an explicit local-only policy in place.

On a server already accepting remote connections, run `phux pair` in a
private terminal. Scan the code on a phone or follow the **Computer**
instructions on your other computer. Keep the link out of shell history,
logs and screenshots. If it expires or has already been used, generate a
fresh link on the server.

**The link is a secret.** It works once and expires unused after ten
minutes; the device that pairs keeps working until revoked. The token and
enrollment ticket sit after the `#`, so a browser never sends them to
phux.sh. `phux pair --qr` shows only the QR, for a phone; `--json` prints
one document for scripts.

## Relays

When neither machine can reach the other, run a relay both can reach:

```sh
# on the relay
phux relay pair --route home          # prints a token, a fingerprint, and the next command
phux relay run --listen 0.0.0.0:4433

# on the server: paste the token at the prompt
phux relay connect relay.example:4433 --cert-fingerprint AB:CD:...
phux pair --relay-route home          # a link for each device
```

`phux relay connect` stores the token owner-only, writes the server's
`[[connector]]` entry ([config](./reference/config.md)), sets
`[policy] mode = "paired"` if it is unset, and restarts a running server in
place, panes kept, then waits for the tunnel. The server dials out, so it
needs no open port. **The relay sees only ciphertext**: TLS runs end to end
with the server inside the relayed stream.

`phux relay run` logs each tunnel and bridged consumer; on the server,
`phux doctor` shows the tunnel as `Remote reach … through relay`. A token the
relay refuses (rotated by a second `phux relay pair`) says so in the server
log and in `phux doctor`; give the new one to `phux relay connect`.

## Direct device connections

When the machines share no network and you run no relay, connect them
device to device over [iroh](https://www.iroh.computer):

```sh
# on the server
phux pair --iroh                      # a link for each device
```

The device dials the server by its public key, not by an address. iroh
punches through NAT for a direct path, and falls back to n0's public relays
when it can't. Neither machine needs an open port.

`phux pair --iroh` sets `[iroh] enabled = true`
([config](./reference/config.md)), sets `[policy] mode = "paired"` if it is
unset, and restarts a running server in place, panes kept. The link carries
the server's endpoint (`iroh://` and 64 hex digits) and pins the server's
certificate authority. Register it like any other link: `phux host add mini
--code LINK`.

**n0's relays see only ciphertext.** TLS runs end to end with the server
inside the iroh connection, just as through a phux relay. Both layers use
the post-quantum key exchange. The server's key lives owner-only at
`iroh/secret.key` in its state directory. Delete it to change the endpoint,
then re-pair every device.

While the iroh endpoint is the server's only door, a plain `phux pair` mints
iroh links too. The phux phone app pairs the same way: scan the QR `phux pair
--iroh` prints. In the desktop app on a computer with no tailnet, Settings › Remote hosts
› **Pair without Tailscale** does both steps. `phux host ls` shows an iroh
host's CA pin as `pin`.

## Linking machines

A **hub** lists and routes to other servers, its **satellites**, whose panes
appear on the hub as `edge/@7`.

```sh
phux host add me@edge --role satellite    # on the hub
phux service install --hub
```

A satellite that can't accept connections dials out instead:

```sh
phux host ticket sandbox     # on the hub: a code good for ten minutes
phux host join -             # on the sandbox: paste the code
```

**Joining a hub gives the hub full control of the satellite**, as the user
the satellite's server runs as. `phux host ticket --mail-only` and
`phux host join --mail-only` share only mail and claims, with no terminal
access. `phux host ticket --share-only NAME[/prefix]` and
`phux host join --share-only` open only the share channel
(`phux-share/1`): the hub registers no `inbound://` entry and enrolls a
share credential, and the joining server does not dial the hub, so neither
side reaches a terminal. `--access ro` or `rw` (default `rw`) sets the
grant. The grant lasts one hour by default and twelve at most;
`--no-expiry` makes a named share-only machine last until it is revoked.

A full join writes `link = "full"` on the hub's satellite entry. That
marker is an implicit read-write grant on every `[[share.entries]]`
folder, narrowed by `joined` (`rw`, `ro`, or `none`) and `exclude`. It is not
owner access: the machine cannot create shares, change config, or mint
grants. Mail-only satellites are not registered, and a missing or
unreadable marker grants no share. Adding a `[[share.entries]]` folder
makes it read-write for every full-joined machine. `enabled = false`, or
a hub with no entries, exposes nothing.

The hub must run `paired`; the satellite can
stay `local`. A share key and a full join both dial `phux-share/1`.
`Command::Share` on the terminal channel is the owner and local clients
only. Remote share commands are in [Shares](share.md). A satellite credential opens no terminal on the hub. To cut a
satellite off, `phux workload revoke` its credential on the hub and
`phux host rm` it. A share credential is refused on the terminal, satellite,
and coordination channels.

### Mail across a hub

On a joined satellite, `phux mail`, `phux claim`, and the MCP mail and claim
tools use the hub's store, so agents on both sides share mail and claims
([mail and path claims](./agents.md#mail-and-path-claims)). Each side
addresses as it would at home: in box `min-api`, the hub's `@749` is
`hub/@749`; on the hub, the box's `@3` is `min-api/@3`.

The hub files everything a satellite does under that satellite's name. A
satellite can write to any address and list every claim, but cannot read,
take, or acknowledge the hub's mail or renew or release its claims. If the
hub is unreachable the command fails; it never falls back to the local
store. A machine added with `phux host add --role satellite` keeps its own
mail. Claims compare paths as written, so a box that sees the project at
another path does not conflict with the hub.

### Minimal boxes

[Minimal](https://minimal.dev) boxes join a hub as satellites through
[`integrations/minimal`](../integrations/minimal/README.md), a script over
`phux host ticket` and `phux host join`.

## Signed fleet reports

Use `phux fleet` to share counts without giving the recipient a terminal
login. Each leaf reads the local terminals visible to its credential and
counts their structured agent records. A terminal with no usable record
counts as `unknown`. A terminal with several conversations still counts
once. `done` is a reported lifecycle state, not proof of successful work.
The collector never reads screens. On a hub the initial inventory still
queries linked machines; only local terminals enter the counts. Prefer
collecting directly at each origin. A local read times out after five seconds.

### Set up a reporting policy

On each reporting machine, use a private directory outside source control
accessible only to the trusted reporting account. Keep signing keys away
from agents and untrusted processes, including those running under the same
user. Generate a separate key for each reporter and each parent:

```sh
phux fleet keygen --key node.key
```

This creates a new owner-only file and prints the public key as JSON.
Provision the public keys through an authenticated administrative channel.
On the verifier, protect `policy.json` against edits by senders. Replace
the example pin with the 64 hexadecimal characters from `public_key`:

```json
{
  "max_age_seconds": 3600,
  "children": [
    {"source": "lab-a", "public_key": "REPLACE_WITH_VERIFIED_PUBLIC_KEY"}
  ]
}
```

Choose a fresh 128-bit challenge for each collection, for example with
`openssl rand -hex 16`. Distribute that same 32-digit hex string as `ROUND`
to the participating machines. Use the verifier's original value when
checking replies. Never copy a round ID out of an incoming report.

```sh
# At the origin
phux fleet report --source lab-a --key node.key --round "$ROUND" > lab-a.ndjson

# At the receiving site, with no server connection required
phux fleet verify --policy policy.json --round "$ROUND" < lab-a.ndjson
```

For larger fleets, concatenate the signed lines from disjoint children.
Each parent verifies its direct children and signs one aggregate with its
own key. The next level pins that parent's public key. For example, with
both labs in the campus policy:

```sh
cat lab-a.ndjson lab-b.ndjson |
  phux fleet combine --source campus --key campus.key \
    --policy campus.json --round "$ROUND" > campus.ndjson
phux fleet verify --policy regions.json --round "$ROUND" < campus.ndjson
```

`verify` emits a local result, including missing and degraded direct
children. Forward only `report` or `combine` output. Preserve the terminating
newline. Limit policy files to 1 MiB and each input line to 4096 bytes.
Set transport deadlines and close stdin to finish the collection.

- **0:** all expected sources accounted for, with no reported degradation.
- **1:** usable partial output. At least one source is absent, a child
  reported partial coverage or the origin reported a degraded read.
- **2:** no usable total. Examples include empty input, conflicting pins,
  duplicate or unknown sources, invalid signatures, malformed input,
  overflow, expired data or a timestamp ahead of the verifier's clock.

### Trust and offline transfer

Each Ed25519 signature covers the version, source, round, observation time
range, leaf count, partial flag and counts. A parent preserves the oldest
and newest times. Synchronize clocks and choose a maximum age that includes
approved transfer delays. The checks are stateless: re-verification of the
same round is possible. Record completed rounds externally if consuming
each round once matters.

The parent attests to its subtree. A compromised parent can lie. Only pin
signers trusted for the entire scope they report. Keep branches disjoint:
independent aliases or credentials pointing at the same inventory can
double count. Remove or replace a pin locally to revoke or rotate it.
Use separate policies and signing keys for separate trust domains.

Signatures provide integrity, not confidentiality. Counts, source names
and timestamps can themselves be sensitive. Transfer only through approved
encrypted channels or controlled offline media, with local inspection and
retention rules. Verification requires no remote service. A report conveys
no authority to launch, approve, interrupt or attach. Use separate scoped
origin credentials for those actions. Avoid reverse join across trust domains.

## Signed work assignments

[Issue, admit and recover signed work](./fleet-assignments.md) with a separate
signing key and a launch policy controlled by the destination.

## Managing credentials

```sh
phux pair ls                     # tokens: unused, active, expired
phux pair revoke ID
phux pair prune --unused-for 30d
phux workload list               # enrolled client certificates
phux workload revoke sha256:...
phux host renew mini
```

Revoking refuses new connections and closes the live ones it admitted, with
no restart. It does not stop programs in panes. `phux host rm` only forgets
a machine locally; it revokes nothing. [File locations](./reference/files.md)
lists every credential file.

## Troubleshooting

`phux doctor` on the server checks the listener, the certificate, and
whether the advertised address is reachable.

- **`could not install phux`**: release builds exist for Apple silicon macOS
  and glibc Linux (x86_64, arm64). Run the install script on the host to see
  its output.
- **`Host key verification failed`**: verify the fingerprint before
  [accepting a changed key](./ssh.md#when-the-host-key-changes).
- **`no answer within 5s; is UDP filtered?`**: check `phux host ls` for an
  SSH route. Verify the server address, listener and UDP policy (default
  port 8788). If direct connections are blocked, use SSH or a relay.
- **Token revoked or certificate authority changed**: run
  `phux host add NAME` again.
- **`incompatible protocol`**: the releases are too far apart. Follow
  [Versions](./troubleshooting.md#versions) on the remote machine.
- **Older remote server, same protocol major**: `ssh HOST phux update`, then
  `ssh HOST phux upgrade`; panes survive.
- **A paired phone can't close or organize panes**: it was enrolled before
  those permissions existed. On the server, `phux workload repair-paired
  sha256:ID` (from `phux workload list`), then reconnect the phone.
