# Minimal boxes as phux satellites

[Minimal](https://minimal.dev) runs agents in isolated boxes. This script
makes every box join this machine's phux as a linked machine `min-NAME`,
its panes as `min-NAME/@N`, and leave when the box is destroyed. It needs
[Bun](https://bun.sh), `phux` and `min` on `PATH`, and uses only public
phux commands: `phux host ticket`, `phux host join` inside the box,
`phux host rm`, `phux workload revoke`, and `phux new`.

```sh
bun integrations/minimal/phux-minimal.ts setup
min session activate     # the box appears as min-NAME
```

A box cannot be dialed, but it reaches this machine's loopback as
`host.min.internal`. The hub needs `[policy] mode = "paired"`, to run as a
hub, and a QUIC listener on loopback or all addresses, for example
`phux service install --hub --quic 127.0.0.1:8788 --adopt`.

`setup` writes a `phux` Minimal loadout that copies a Linux phux into each
box and starts its server, adds it to `default_loadouts`, and installs a
per-user service (launchd on macOS, systemd on Linux) running `watch`. On
macOS the box binary is this phux's version for Linux, fetched with the
official installer; pass `--box-phux PATH` to pick another, which a next or
source build needs. `--no-service` skips the service and runs one `sync`.

The watcher joins each new box with a single-use ticket, handing the join
code to `phux host join -` inside the box over stdin, and opens a session
`min-NAME` here whose pane is a shell in the box. Destroying the box ends
that session, and the next pass removes its satellite and revokes its
credential. Boxes with `--no-loadouts`, `--network none`, or egress that
blocks `host.min.internal` never join.

| Verb | What it does |
| --- | --- |
| `setup` | the loadout, the default, and the watcher service |
| `sync` | one pass: join running boxes, forget destroyed ones |
| `watch [--interval SECONDS]` | `sync` every 2s until stopped; what the service runs |
| `remove` | stop the watcher, remove the loadout, forget every box |

Every verb takes `--hub HOST:PORT` (default: `host.min.internal` on this
server's QUIC port) and `--min PATH`. A satellite of the same name that this
script did not mint is left alone.

This replaces the `host minimal` verb phux used to ship, and keeps its
state file and service label: run `setup` once to rewrite a watcher service
that verb installed.

## Checks

```sh
cd integrations/minimal && bun test
```

The tests drive `sync` against fake `phux` and `min` commands; nothing
touches a real box or server.
