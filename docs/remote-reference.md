---
group: connect
order: 0
nav: Remote access in detail
---

# Remote access in detail

Look up who can connect, which route a connection takes, and how to add, link
or remove a machine.

To reach another computer for the first time, start with
[From another machine](./remote.md).

```text
laptop ──QUIC (UDP 8788)──────────▶ server
   └─────ssh (one visit / fallback)─▶
phone ───QUIC or WSS───────────────▶ server
no direct route: laptop ──relay / iroh──▶ server
```

## Adding a machine

`phux host add me@mini` uses [SSH](./ssh.md) to set up a service that
starts at boot. It sets `[policy] mode = "paired"`, opens QUIC on UDP 8788,
enrolls a client certificate and token, and saves the host as `mini`.
Rerun it to repair the connection.

- Add `--install` to install or update phux. A running server keeps its panes.
- If SSH can't find phux, pass `--remote-phux /opt/homebrew/bin/phux` with
  the actual path. phux remembers it.
- If another program there has the port, phux takes the next free one, up to
  8797. Choose one yourself with `--quic-port`. To save a second endpoint,
  `phux host add mini:9788` creates `mini-9788` alongside `mini`.

[All host options](./reference/cli.md#phux-host-add)

### Machines on your tailnet

```sh
phux host discover            # Mac/Linux on tailnet
phux host discover --login    # sign in/reconnect Tailscale
phux host add mini.tail1234.ts.net --name mini --install
```

Check the host key. Desktop: **Add a host**. Unpaired: [Who can connect](#who-can-connect).

## Using a machine

```sh
phux attach mini                 # QUIC direct
phux ls --all                    # sessions everywhere
phux new --remote mini scratch   # create there
phux host ls
```

Session commands (`ls`, `new`, `kill`, `rename`, `detach`, `upload`, `download`, `cp`, `whoami`, `forward`) accept `--remote NAME`. Pane commands act on their own server; script remote panes over SSH or by [linking machines](#linking-machines).

## Moving files

Upload to `scratch` on `mini`:

```sh
phux upload --remote mini scratch ./notes.md
```

Prints the path, leaves pane input alone, and protects existing files; copy back with that path and a fresh filename.

```sh
phux download --remote mini /absolute/path/to/notes.md ./returned.md
```

`phux cp [HOST:]SRC HOST:` copies between hub-readable hosts. `SRC` is an absolute hub path or `HOST:/absolute/path` on a satellite. Destination `HOST:` (no path) lands in that host's upload sandbox, where the server picks directory/name and prints the path. A live terminal selects the destination (`--pane` overrides); else: `no live terminal on HOST; open one or pass --pane`. Publishing requires matching source and destination SHA-256 digests.

## Who can connect

`[policy] mode` sets default admission:

| Mode | Lets in |
| --- | --- |
| unset or `local` | Local socket only. A configured network listener or relay prevents startup. |
| `paired` | Local socket, plus network connections with an enrolled certificate and token. |

Under `paired`, only the default profile auto-listens on its detected private address (Tailscale or `PHUX_OVERLAY_ADDRS`): TCP 8787 (WSS), UDP 8788 (QUIC). Configuring one transport leaves the other automatic; `PHUX_NO_AUTO_LISTEN` limits listening to configured listeners. Lockout: [machine policy](./machine-policy.md).

At pairing the client pins the server's certificate authority and checks it every connection; a token alone grants nothing. `phux host add` certificates last 90 days; `phux doctor` warns two weeks before expiry; `phux host renew mini` renews.

Three `paired` exceptions:

- [Organization-managed credentials](./security.md#managed-by-an-organization): registered certificate, no pairing token.
- [Tailnet owner access](./config.md#tailnet-owner-devices): your own Tailscale devices connect over QUIC without either.
- [Share links](#sharing-a-session-read-only): a browser watches one session over WSS with the link's token alone.

Network connections (including relay hops) prefer X25519MLKEM768, falling back to X25519.

## Who can do what

**A `phux host add` machine can do everything you can there**, including typing into panes; add only machines you control. **The local socket gives full access to any program running as your user.** Other keys/grants: [Security](./security.md#scopes).

## Attaching over SSH

`phux attach --ssh me@box` needs no pairing or service ([SSH](./ssh.md#attaching-over-ssh)).

## Pairing with a link

`phux doctor` checks reachability. With policy unset and remote devices intended, `phux pair --enable` sets paired mode, restarts keeping panes, and attempts to pair; explicit local-only policy stays.

On a server already accepting remote connections, run `phux pair` in a private terminal. Scan the phone code or follow the **Computer** steps. Keep links out of shell history, logs and screenshots; regenerate if expired or used.

**The link is a secret.** It works once and expires unused after ten minutes; paired devices persist until revoked. Token and ticket follow `#`, so browsers never send them to phux.sh. `phux pair --qr` prints only the phone QR; `--json` one script document.

### Confirming a pairing

On the `next` channel; not in a numbered release yet.

`phux pair --confirm` stops a copied link from pairing silently. When a device opens the link, `phux pair` shows a six-digit code made from the link's ticket and the device's own key, and asks whether the device shows the same one; an enrolling computer prints it during `phux host add`, and the phux phone app shows it on its pairing screen. Nothing pairs and the link's token does not work until you answer yes; no, or no answer within 45 seconds, refuses the device and spends the link. From another terminal, `phux pair confirm CODE` or `phux pair reject CODE` answers. The server must run a phux that knows `--confirm` (`phux upgrade` first): an older one refuses every enrollment ticket until the confirm ticket is cleaned out a day later.

### Inviting somebody to one block

```sh
phux pair --only plan --may type --as Ana
```

The link lets one person see the block `plan`, and with `--may type` also type
into it. They get nothing else of this computer. Without `--may` they only look.

- It works once, for ten minutes. Who paired with it stays for a year, or as
  long as `--expires` says.
- Others read them as `Ana (guest)`.
- They don't answer questions that the block asks, and approve nothing.
- They do read the name of the session that the block is in.
- `phux pair ls` lists them, and `phux pair revoke t-ID` ends one at once. All
  of a block end when it is closed for good.

A phux 2.0 from before guests, as after `phux update --rollback`, still lets in who
has paired, and neither lists them in `phux pair ls` nor ends them with their
block. `phux workload list` shows them there and `phux workload revoke` ends them.
A link that nobody used yet does not work there.

Whoever may type into a terminal has your shell, and whoever may type into a web
page reaches [what this computer reaches](./authority.md#a-page-reaches-the-network).

## Sharing a session read-only

On the `next` channel; not in a numbered release yet.

`phux share link` prints a link anyone can open in a browser to watch one session live, with nothing to install:

```sh
phux share link api --ttl 30m    # default 1h, at most 1d
phux pair ls                     # the link is listed with your credentials
phux pair revoke ID              # ends it now, open views included
```

The viewer cannot type, paste, resize, take input, kill, open another session, forward a port, or read a file; the server refuses each, whatever the page sends. The link follows the session through a rename and dies at expiry or on revoke; the server keeps only its SHA-256 hash, in the owner-only token store. It needs a WebSocket listener (`[policy] mode = "paired"`), and the browser must trust that listener's certificate (`--host` names the address browsers dial). **The link is a secret**: anyone holding it can watch until it ends. [Security](./security.md#share-links) has the details.

## Relays

When neither machine can reach the other, run a relay both can reach:

```sh
# on the relay
phux relay pair --route home          # token/fingerprint/next command
phux relay run --listen 0.0.0.0:4433

# server: paste token
phux relay connect relay.example:4433 --cert-fingerprint AB:CD:...
phux pair --relay-route home          # device links
```

`phux relay connect` stores the token owner-only, writes the server's `[[connector]]` entry ([config](./reference/config.md)), sets `[policy] mode = "paired"` if unset, restarts a running server in place keeping panes, then waits for the tunnel. The server dials out, needing no open port. **The relay sees only ciphertext**: TLS runs end to end inside the relayed stream.

`phux relay run` logs tunnels and bridged consumers; `phux doctor` shows `Remote reach … through relay`. A refused token (rotated by another `phux relay pair`) shows in server logs and `phux doctor`; pass the new one to `phux relay connect`.

## Direct device connections

Without a shared network or relay, use device-to-device [iroh](https://www.iroh.computer):

```sh
# on the server
phux pair --iroh                      # device links
```

Devices dial the server's public key, not an address. iroh punches through NAT or falls back to n0's public relays; no open port is needed.

`phux pair --iroh` sets `[iroh] enabled = true` ([config](./reference/config.md)), sets `[policy] mode = "paired"` if unset, and restarts a running server in place keeping panes. The link carries the `iroh://` endpoint (64 hex digits) and pins the certificate authority; register it with `phux host add mini --code LINK`.

To keep relayed traffic off n0's servers, run [`iroh-relay`](https://docs.rs/iroh-relay) yourself and name it; devices need no change:

```toml
[iroh]
enabled = true
relays = ["https://relay.example.com"]
```

**n0's relays see only ciphertext.** TLS runs end to end inside iroh, as through a phux relay; both layers use post-quantum key exchange. Delete the owner-only key `iroh/secret.key` in the state directory to change the endpoint, then re-pair every device.

While iroh is the server's only door, plain `phux pair` also mints iroh links. The phone app scans the QR from `phux pair --iroh`; desktop without a tailnet uses Settings › Remote hosts › **Pair without Tailscale**. `phux host ls` shows an iroh host's CA pin as `pin`.

## Linking machines

A **hub** lists and routes to its **satellites**, whose panes appear on the hub as `edge/@7`.

```text
hub (paired) ◀── mail + claims + shares live in the hub's store
   │  ▲
   │  └── satellite dials out: `phux host join CODE`
   └───── hub dials satellite: panes as edge/@7
```

```sh
phux host add me@edge --role satellite    # on the hub
phux service install --hub
```

Unreachable satellites dial out:

```sh
phux host ticket sandbox     # hub: code valid ten minutes
phux host join -             # sandbox: paste code
```

A hub and a satellite must speak the same protocol major. When they don't, the
hub says which one needs updating and stops dialing: `satellite edge is
unreachable: this hub needs updating…`. Run `phux update` where it says. The hub
looks again every ten minutes, or sooner when you use the satellite, at most
once a minute. Everything on the satellite keeps running meanwhile.

**Joining gives the hub full control of the satellite** as its server's user. Narrower joins limit sharing:

| Join | Grants |
| --- | --- |
| full | Hub controls satellite terminals; mail, claims and shares are shared. |
| `--mail-only` | Mail and claims only. No terminal access; the satellite is not registered on the hub. |
| `--share-only` | Only `phux-share/1`: no hub `inbound://` entry, hub enrolls a share credential, satellite doesn't dial hub, neither side reaches a terminal. `--access ro`/`rw` (default `rw`) sets grant duration: one hour default, twelve max; `--no-expiry` keeps a named machine until revoked. |

A full join writes `link = "full"` on the hub's satellite entry: implicit read-write on every `[[share.entries]]` folder, narrowed by `joined` (`rw`/`ro`/`none`) and `exclude`, but no owner rights (creating shares, changing config, minting grants). Mail-only satellites are unregistered; a missing/unreadable marker grants no share. A new `[[share.entries]]` folder is read-write for every full-joined machine; `enabled = false` or no entries exposes nothing.

The hub must run `paired`; the satellite may stay `local`. Share keys and full joins dial `phux-share/1`; `Command::Share` is owner/local only. Remote share commands: [Shares](./share.md). A satellite credential opens no hub terminal; cut one off with `phux workload revoke` (hub) plus `phux host rm`. Share credentials are refused on terminal, satellite, and coordination channels.

### Mail across a hub

On a joined satellite, `phux mail`, `phux claim`, and MCP mail/claim tools use the hub's store, sharing mail and claims ([mail and path claims](./agent-reference.md#mail-and-path-claims)). Address as at home: in box `min-api`, hub `@749` is `hub/@749`; on the hub, box `@3` is `min-api/@3`.

Hub files satellite work under its name. A satellite writes any address, lists every claim, but cannot read, take, or acknowledge hub mail or renew/release claims. An unreachable hub fails the command; never fall back locally. `phux host add --role satellite` keeps its own mail. Claims compare paths as written, so another mount path doesn't conflict with the hub.

### Minimal boxes

[Minimal](https://minimal.dev) boxes join a hub as satellites through [`integrations/minimal`](../integrations/minimal/README.md), a script over `phux host ticket` and `phux host join`.

## Signed fleet reports

Use `phux fleet` to share counts without terminal login. Each leaf counts structured agent records in local terminals visible to its credential. No usable record is `unknown`; multiple conversations count once. `done` is reported state, not success proof. The collector never reads screens. On a hub, initial inventory queries linked machines but counts only local terminals; collect at each origin (five-second local timeout).

### Set up a reporting policy

Each reporting machine needs a private directory outside source control, readable only by the trusted reporting account. Keep signing keys from agents and untrusted processes, including same-user ones. Generate separate keys per reporter and parent:

```sh
phux fleet keygen --key node.key
```

Creates an owner-only file, printing the public key as JSON. Distribute public keys through authenticated admin channels. On the verifier, protect `policy.json` from sender edits. Replace the example pin with 64 hex chars from `public_key`:

```json
{
  "max_age_seconds": 3600,
  "children": [
    {"source": "lab-a", "public_key": "REPLACE_WITH_VERIFIED_PUBLIC_KEY"}
  ]
}
```

Pick a fresh 128-bit challenge each collection (e.g. `openssl rand -hex 16`); distribute its 32-digit hex as `ROUND`. Check against your original value; never copy a round ID from reports.

```sh
# At the origin
phux fleet report --source lab-a --key node.key --round "$ROUND" > lab-a.ndjson

# receiving site, no server
phux fleet verify --policy policy.json --round "$ROUND" < lab-a.ndjson
```

For larger fleets, concatenate signed lines from disjoint children. Each parent verifies direct children and signs one aggregate with its key; the next level pins that parent's key. With both labs in the campus policy:

```sh
cat lab-a.ndjson lab-b.ndjson |
  phux fleet combine --source campus --key campus.key \
    --policy campus.json --round "$ROUND" > campus.ndjson
phux fleet verify --policy regions.json --round "$ROUND" < campus.ndjson
```

`verify` emits a local result, including missing/degraded direct children. Forward only `report`/`combine` output; preserve the final newline. Policy files max 1 MiB; input lines max 4096 bytes. Set deadlines and close stdin to finish.

- **0:** all expected sources present, no reported degradation.
- **1:** usable partial output: missing source, partial child coverage, or degraded origin read.
- **2:** no usable total: empty or malformed input, conflicting pins, duplicate or unknown sources, bad signatures, overflow, expired data, or a future timestamp.

### Trust and offline transfer

Each Ed25519 signature covers version, source, round, observation time range, leaf count, partial flag and counts. A parent keeps oldest and newest times. Synchronize clocks; max age should include approved transfer delays. Checks are stateless, so record completed rounds externally if each may be consumed once.

The parent attests to its subtree; a compromised parent can lie. Pin only signers trusted for their whole reported scope. Keep branches disjoint, or aliases/credentials for one inventory double count. Remove or replace a pin locally to revoke/rotate it. Use separate policies and keys per trust domain.

Signatures give integrity, not confidentiality; counts, source names and timestamps may be sensitive. Transfer only over approved encrypted channels or controlled offline media, with inspection and retention rules. Verification needs no remote service. A report grants no authority to launch, approve, interrupt or attach; use separate scoped origin credentials. Avoid reverse joins across trust domains.

## Signed work assignments

[Issue, admit and recover signed work](./fleet-assignments.md) with a separate signing key and a launch policy controlled by the destination.

## Managing credentials

```sh
phux pair ls                     # tokens: unused/active/expired
phux pair revoke ID
phux pair prune --unused-for 30d
phux workload list               # enrolled certs
phux workload revoke sha256:...
phux host renew mini
```

Revoking refuses new connections and closes admitted live ones without restart, but keeps pane programs running. `phux host rm` only forgets a machine locally; it revokes nothing. [File locations](./reference/files.md) lists every credential file.

## Troubleshooting

`phux doctor` on the server checks listener, certificate, and advertised address reachability.

- **`could not install phux`**: release builds cover Apple silicon macOS and glibc Linux (x86_64, arm64). Run the host's install script for output.
- **`Host key verification failed`**: verify the fingerprint before [accepting a changed key](./ssh.md#when-the-host-key-changes).
- **`no answer within 5s; is UDP filtered?`**: check `phux host ls` for an SSH route; verify server address, listener and UDP policy (default 8788). If blocked, use SSH or a relay.
- **Token revoked or certificate authority changed**: rerun `phux host add NAME`.
- **`incompatible protocol`**: releases too far apart; follow [Versions](./troubleshooting.md#versions) remotely.
- **Older remote server, same protocol major**: `ssh HOST phux update`, then `ssh HOST phux upgrade`; panes survive.
- **A paired phone can't close sessions, or organize panes**: it predates those permissions; on the server run `phux workload repair-paired sha256:ID` (from `phux workload list`), then reconnect.

### Other VPNs and odd routes

**A VPN other than Tailscale.** Set `PHUX_OVERLAY_ADDRS` to this machine's VPN address, replacing Tailscale discovery; an empty or invalid list disables it. Example: default profile with [`paired` mode and automatic listeners](#who-can-connect).

With a `phux service install` unit, run `systemctl --user edit phux.service` and add `Environment=PHUX_OVERLAY_ADDRS=100.92.1.7` under `[Service]` (use your address both places). **Save your work: restarting ends running jobs.** From outside phux:

```sh
phux server restart
PHUX_OVERLAY_ADDRS=100.92.1.7 phux pair
```

**A paired device keeps reconnecting.** `remote-replies` in `phux doctor` means this machine has no route back. Check `route -n get ADDR` (macOS) or `ip route get ADDR` (Linux) and fix it.

**A phone will not pair.** It must share the link's network with one VPN or DNS profile active. On iOS, allow Local Network; otherwise use a [relay](#relays).
