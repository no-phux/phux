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
The service uses its
private runtime directory as `HOME` so each start builds fresh panes.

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
Use 1–32 simple unit names without `.service`. Cloud-init runs on first
boot; changing user data doesn't update a running machine.

Connect to the machine's management address, not its floating service IP:

```sh
ssh -t phuxops@ash-001 'phux --socket /run/phux-ops/server.sock attach ops'
```

Detach with `Ctrl-a d` and repeat the command to return to the same panes.
For automation, replace `attach ops` with `ls --json ops`. Restarting
`phux-ops.service` discards this console and rebuilds it from the unit list.
