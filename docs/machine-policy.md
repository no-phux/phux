---
group: connect
order: 3.5
---

# Machine policy

What an administrator of a machine turns off for every one of its users.
It overrides every user config, flag and environment variable. The threat
model around it is in [Security](./security.md).

An administrator can turn features off for every user of a machine in
`/etc/phux/policy.toml`. Root must own the file and its directory, no one
else may write either, and no user config or flag overrides it.

```toml
allow-remote = false      # no network listener, iroh, relay or hub uplink
allow-pairing = false     # `phux pair` mints nothing
allow-relay = false       # no relay tunnel
allow-forwarding = false  # no `phux forward`
allow-share = false       # disable file sharing; keep revocation available
managed-by = "Example IT" # named in every refusal
min-version = "1.0.0"     # an older phux locks everything
```

Each `allow-*` key defaults to `true`, and `allow-remote = false` locks
pairing and relays too. A starting server leaves each locked entry point
closed and logs it; with remote access locked it runs as
`[policy] mode = "local"`. `phux pair`, `phux relay`, `phux forward` and
`phux service install --quic` refuse, naming who manages the machine. The
server reads the policy when it starts, so `phux upgrade` applies a change
without closing panes.

On macOS an MDM tool (Jamf, Kandji, Intune and the like) can set the same
keys with a configuration profile for the `sh.phux.policy` domain instead
of dropping the file. Install it at device (computer) level: phux reads
only `/Library/Managed Preferences/sh.phux.policy.plist`, which macOS keeps
root-owned, and never a user's own preferences. When both the file and a
profile exist, a feature either one turns off stays off. In Jamf, add
**Application & Custom Settings**, upload a plist with the keys above and
the preference domain `sh.phux.policy`; or start from the sample profile
[phux-policy.mobileconfig](./assets/phux-policy.mobileconfig) with your own
`PayloadUUID`s (`uuidgen`). `Payload*` keys are ignored;
every other key means the same as in the file.

`phux policy` lists each feature as allowed or locked and the key that
locked it, noting when the profile locked it; `--json` is for scripts (each
feature's `source` is `file` or `profile`, and `profile` describes the
profile). A file or profile root doesn't own, that others can write, or
that doesn't parse locks everything, and `phux policy` then
exits 1 and prints the `chown` or `chmod` that fixes it. A key this phux
doesn't know only warns, so a policy written for a newer phux still
applies.

`phux status` and `phux doctor` also name who manages the machine and what
its policy turns off (`machine_policy` in `phux status --json`), and
`phux doctor` never offers a fix the policy refuses.

## Network controls

Both sources can set this table. In a profile, use a dictionary named
`network`, boolean switches and arrays of strings. All configured lists
apply together. Omit an allow list for no restriction; an empty allow list
admits nothing. A denial in either source wins.

```toml
[network]
allow-transports = ["unix", "ws"]
deny-transports = ["overlay", "iroh"]
require-plugin = true
plugin-paths = ["/opt/phux/net/corporate"]
allow-hosts = ["corp.example"]
deny-hosts = ["retired.corp.example"]
allow-ingress = ["192.0.2.0/24", "2001:db8::/32"]
```

Configure the matching [network plugins](./network-plugins.md) separately.
With `require-plugin`, a remote path without a provider is refused, including
anonymous browser listeners and datagram transports. Unix owner access is
independent; excluding `unix` prevents a new local server from starting.
`plugin-sha256` permits only routes with a matching configured SHA-256 pin;
the executable is verified at startup of each provider. A path identifies
the program, including its name. Two different providers for the same
direction are a conflict. Keep arguments free of credentials.

Transport names: `unix`, `ws` (including WSS), `quic`, `relay` (also
requires QUIC), `iroh`, `ssh`, `forward`, `push`, `probe`
(local agent endpoint checks), `overlay`.
`overlay` controls detection, use of the host Tailscale CLI and known peers
in `100.64.0.0/10` and `fd7a:115c:a1e0::/48`. This also affects other
networks sharing those ranges. To prevent
traffic on an already routed interface use address rules and OS controls.
These are phux connection controls, not a system firewall. See
[enterprise deployment](./enterprise-security.md).

`allow-hosts` and `deny-hosts` match the destination and its subdomains
at DNS label boundaries, ignoring case and a final dot. Use ASCII names.
An IP literal cannot stand in for an allowed DNS name. Use
`allow-egress` and `deny-egress` for direct peer CIDRs, `allow-ingress`
and `deny-ingress` for accepted peer CIDRs. There is no reverse DNS
trust. `allow-relays` and `deny-relays` match exact relay IP and port,
for example `["192.0.2.9:443", "[2001:db8::9]:443"]`.
Unknown addresses fail closed under address rules. In particular a
plugin resolving its own DNS cannot prove the destination IP before it
connects: enforce CIDRs at the proxy for those routes. The handed-off
TCP peer (the proxy for CONNECT) is checked before sending any data.
SSH aliases and
iroh paths cannot prove a DNS destination. A relay listener cannot check
individual source addresses and refuses to start under ingress rules.

```sh
phux policy show --explain
phux policy show --explain --transport ws --host build.corp.example --peer 192.0.2.8:443 --json
phux policy show --explain --listen --transport quic --peer 192.0.2.2:55000
```

The `explain` object lists per-source settings and decisions. These are
policy checks only: no DNS, connection, executable launch or verification
of installed bytes. Check `allowed` in the selected row. A trusted policy
can deny an operation while the inspection command succeeds. Reapply the
policy to running servers before relying on changed listener rules.

## Web pages

`websocket-origins` names the only browser origins a phux WebSocket
listener admits:

```toml
websocket-origins = []                     # no web page may connect
# websocket-origins = ["https://phux.sh"]  # only this one
```

When it's set, loopback pages and `PHUX_WS_ALLOWED_ORIGINS` no longer
count, and token-gated listeners check it too. A refused page gets HTTP
403. Native clients send no `Origin` header and still connect. If both the
file and a profile set it, only origins on both lists are allowed. A policy
that can't be trusted, or that needs a newer phux, admits no web page.
Without the key, the anonymous loopback listener admits loopback pages plus
whatever `PHUX_WS_ALLOWED_ORIGINS` names, and token-gated listeners leave
browsers to the token.
