---
group: build
order: 9
---

# macOS leases

Test a graphical app in a temporary macOS VM without taking over your desktop.

Run `scripts/macos-lease.sh run` in a pane on a Mac hub. It clones a
prepared [Tart](https://tart.run) image, shares a folder and joins the VM
as a satellite. Closing the pane removes both the satellite and the clone.

```text
host: phux hub ([policy] mode = "paired")      guest: mac-lease-HHMMSS
  QUIC port 8788 on VM gateway  ◀────────────── guest phux server (satellite)
  shared work folder            ──────────────▶ /Volumes/My Shared Files/work
```

```sh
phux spawn -- scripts/macos-lease.sh run --dir "$PWD"
# prints the satellite name once it answers, e.g. mac-lease-142233
phux spawn --satellite mac-lease-142233 -- phux agent app run "/Volumes/My Shared Files/work/dist/Phux.app"
```

`phux agent app run` in the guest mirrors the app's window and tree under
that pane, and the guest's **phux Server** already holds Screen Recording,
Accessibility and input grants. Call the helper directly as above: `phux
spawn --app` refuses a non-browser macOS app because a pane on your own Mac
holds no grants. Naming an app by its path, as a build outside
`/Applications` needs, takes a guest phux newer than 0.183.0; rebuild the
golden image after a release.

## Host budget

One VM at a time, and never while a CI job runs on the host: every
subcommand waits until no `Runner.Worker` process and no other tart VM is
running. Clones are copy-on-write, so a lease costs disk only for what it
writes, and deleting it frees that.

## Images

Two images are built once, on the host, with no registry:

| Image | Built by | What it adds |
| --- | --- | --- |
| `phux-lease-base` | `scripts/macos-lease.sh base` | the cirruslabs Tahoe vanilla image with SIP off, set from recoveryOS over VNC (needs `vncdo`) |
| `phux-lease-golden` | `scripts/macos-lease.sh golden` | phux from the install script, its service, TCC grants for `sh.phux.server`, and no sleep or screensaver |

Rebuild the golden image after a phux release so leases run the current
server. SIP is off only inside these VMs: with it on, grants can only be
given by clicking in System Settings.

The guest dials the hub's QUIC listener at the VM network's gateway
(`LEASE_HUB_PORT`, default 8788), with a single-use `phux host ticket`, so
the hub needs `[policy] mode = "paired"`.
