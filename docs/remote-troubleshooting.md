---
group: connect
order: 0.5
nav: Remote access problems
---

# When remote access does not work

`phux doctor` on the server checks listener, certificate, and advertised address reachability.

- **`could not install phux`**: release builds cover Apple silicon macOS and glibc Linux (x86_64, arm64). Run the host's install script for output.
- **`Host key verification failed`**: verify the fingerprint before [accepting a changed key](./ssh.md#when-the-host-key-changes).
- **`no answer within 5s; is UDP filtered?`**: check `phux host ls` for an SSH route; verify server address, listener and UDP policy (default 8788). If blocked, use SSH or a relay.
- **Token revoked or certificate authority changed**: rerun `phux host add NAME`.
- **`incompatible protocol`**: releases too far apart; follow [Versions](./troubleshooting.md#versions) remotely.
- **Older remote server, same protocol major**: `ssh HOST phux update`, then `ssh HOST phux upgrade`; panes survive.
- **A paired phone can't close sessions, or organize panes**: it predates those permissions; on the server run `phux workload repair-paired sha256:ID` (from `phux workload list`), then reconnect.

## Other VPNs and odd routes

**A VPN other than Tailscale.** Set `PHUX_OVERLAY_ADDRS` to this machine's VPN address, replacing Tailscale discovery; an empty or invalid list disables it. Example: default profile with [`paired` mode and automatic listeners](./remote-reference.md#who-can-connect).

With a `phux service install` unit, run `systemctl --user edit phux.service` and add `Environment=PHUX_OVERLAY_ADDRS=100.92.1.7` under `[Service]` (use your address both places). **Save your work: restarting ends running jobs.** From outside phux:

```sh
phux server restart
PHUX_OVERLAY_ADDRS=100.92.1.7 phux pair
```

**A paired device keeps reconnecting.** `remote-replies` in `phux doctor` means this machine has no route back. Check `route -n get ADDR` (macOS) or `ip route get ADDR` (Linux) and fix it.

**A phone will not pair.** It must share the link's network with one VPN or DNS profile active. On iOS, allow Local Network; otherwise use a [relay](./remote-reference.md#relays).
