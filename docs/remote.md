---
group: everyday
order: 3
nav: From another machine
---

# From another machine

Leave your agents running on one computer and open them from another. If you can
reach it with ssh, two commands are enough.

## Adding a machine

On the computer in front of you, with your own ssh login in place of `me@mini`:

```sh
phux host add me@mini --install
phux attach mini
```

You're now in the sessions on `mini`, as if you were sitting there. Close the
laptop, change networks, come back: they're still running.

The first command uses ssh to install phux over there if it's missing, set it to
start at boot, and pair the two computers. You only do it once.

**Only add computers you control.** From here you can now do anything there that
you could do at its keyboard.

## Using a machine

See the sessions on every machine, here and there:

```sh
phux ls --all
```

Start one over there, and send it a file:

```sh
phux new --remote mini scratch
phux upload --remote mini scratch notes.md
```

The upload prints where `notes.md` landed on `mini`.

## From your phone

Phones join by scanning a code instead. [Pair a phone](./clients.md#phones).

## Troubleshooting

Start with `phux doctor --remote mini`. It checks the other end and says what to
fix.

- **It can't log in**: get `ssh me@mini` working on its own first.
- **It can't find phux over there**: add `--remote-phux` with the full path, such
  as `/opt/homebrew/bin/phux`.
- **It works, but drops when your network does**: a firewall is blocking UDP port
  8788, so phux is going through ssh. Open the port and run `phux host add` again.
- **You can't reach it with ssh at all**: use [Tailscale](https://docs.phux.sh/tailscale),
  or [a relay](./remote-reference.md#relays) that both computers can reach.

[More fixes](./remote-reference.md#troubleshooting).

## Looking for something?

The details live in [Remote access in detail](./remote-reference.md):

- <a id="attaching-over-ssh"></a>[Attach once, without setting anything up](./ssh.md#attaching-over-ssh)
- <a id="machines-on-your-tailnet"></a>[Find machines on your tailnet](./remote-reference.md#machines-on-your-tailnet)
- <a id="moving-files"></a>[Move files both ways](./remote-reference.md#moving-files)
- <a id="who-can-connect"></a>[Who can connect](./remote-reference.md#who-can-connect)
- <a id="who-can-do-what"></a>[Who can do what](./remote-reference.md#who-can-do-what)
- <a id="pairing-with-a-link"></a>[Pair with a link](./remote-reference.md#pairing-with-a-link)
  <a id="confirming-a-pairing"></a>
- <a id="sharing-a-session-read-only"></a>[Let someone watch a session](./remote-reference.md#sharing-a-session-read-only) (on the `next` channel for now)
- <a id="relays"></a>[Relays](./remote-reference.md#relays)
- <a id="direct-device-connections"></a>[Connect without a relay or an open port](./remote-reference.md#direct-device-connections)
- <a id="linking-machines"></a>[Link machines into a hub](./remote-reference.md#linking-machines)
  <a id="mail-across-a-hub"></a>
  <a id="minimal-boxes"></a>
- <a id="signed-fleet-reports"></a>[Signed fleet reports](./remote-reference.md#signed-fleet-reports)
  <a id="set-up-a-reporting-policy"></a>
  <a id="trust-and-offline-transfer"></a>
- <a id="signed-work-assignments"></a>[Signed work assignments](./fleet-assignments.md)
- <a id="managing-credentials"></a>[List and revoke devices](./remote-reference.md#managing-credentials)
