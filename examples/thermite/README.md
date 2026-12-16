# A host-local console for Thermite

Use the same placement list for the apps and the operator's tabs. Each tab
shows `systemctl status` above a live journal. The apps stay under systemd;
closing a pane stops only its viewer. The console uses a private Unix socket,
outside HAProxy and the application network. The unit limits phux and its
children to Unix sockets, so use a separate login for network diagnostics.

On a fresh Debian 13 image, provide `/usr/local/bin/phux`, `procps` (for
`watch`), and a dedicated non-root `phuxops` login with a home, shell and
SSH access. Grant journal access according to your policy: `systemd-journal`
can read the **whole** system journal. Keep credentials out of user data.
The service uses its private runtime directory as `HOME` so each start
builds fresh panes. Treat `phuxops` as an interactive shell account: anyone
with access to its socket can run commands as that user.

Copy `phux.js` beside `thermite.js`. With the [Latitude plugin](https://github.com/anomalyco/thermite/tree/dev/examples/dns-cloudflare-latitude)
and your existing cloud-init object `base`, declare user data per placement:

```js
import { phuxConsole } from "./phux.js"

const services = ["haproxy", "app-inference", "app-auth"]
const ops = phuxConsole(services)
const boot = latitude.team.UserData("edge-boot", {
  description: "Edge services and host console",
  content: "#cloud-config\n" + JSON.stringify({
    ...base,
    write_files: [...(base.write_files || []), ...ops.write_files],
    runcmd: [...(base.runcmd || []), ...ops.runcmd],
  }),
})
```

Pass `userData: boot.id` to each matching `latitude.servers.Server`.
Use 1–32 distinct unit names without `.service` (ASCII letters, digits,
hyphens and underscores, starting with a letter or digit). Cloud-init runs on first
boot; changing user data doesn't update a running machine.

Connect to the machine's management address, not its floating service IP:

```sh
ssh -t phuxops@ash-001 'systemctl is-active --quiet phux-ops.service &&
  phux --socket /run/phux-ops/server.sock ls -q ops >/dev/null &&
  exec phux --socket /run/phux-ops/server.sock attach ops'
```

Detach with `Ctrl-a d` and repeat the command to return to the same panes.
Restarting `phux-ops.service` discards this console and rebuilds it from the
unit list. Wait for startup before attaching: a phux client can start its
own server if it races a restart. For startup errors, inspect
`journalctl -u phux-ops.service -b` on that machine.

## Inventory across placements

Configure SSH aliases and verify the host keys first. Use Python 3 on the
operator machine:

```sh
python3 examples/thermite/fleet.py ash-001 ash-002 fra-001
```

The script runs `phux --socket /run/phux-ops/server.sock ls --json ops`
as `phuxops` over SSH, with eight concurrent connections at most and a
ten-second deadline per host. It accepts single-label SSH aliases, requires
known host keys and uses noninteractive authentication. Output contains
counts from phux's schema v4, without terminal content, paths or titles.
An unreachable host or invalid listing produces an error row and exit 1;
the other results remain available. **These are viewer counts, not application
health.** A live `watch` can be showing a failed service.

## Verify before rollout

From this directory, run `node check.mjs` (Node 24) and
`python3 -B test_fleet.py`. On Linux with `phux`, Bash, coreutils, awk and
`watch` on `PATH`, run `node check.mjs --linux` to exercise a real isolated
server. The smoke test substitutes deterministic status and journal commands
and checks all six panes and the server's socket types.

For a provider-free Thermite check, copy `phux.js` into a disposable
Thermite stack with this `thermite.js`:

```js
import { phuxConsole } from "./phux.js"
return phuxConsole(["haproxy", "app-auth"])
```

With a local `dev` stage initialized, run `thermite lock` and
`thermite plan --stage dev --json`. Verify the two `write_files` entries
and the order of `runcmd` before composing the fields into server user data.
