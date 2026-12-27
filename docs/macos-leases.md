---
group: build
order: 9
---

# macOS leases

Test a graphical app in a temporary macOS VM, away from your own desktop.

Run `scripts/macos-lease.sh run` in a pane on a Mac. It clones a prepared
[Tart](https://tart.run) image, shares a folder with it, and links the VM to
your phux like [any other computer](./remote-reference.md#linking-machines).
Close the pane, and both the link and the clone are gone.

```sh
phux spawn -- scripts/macos-lease.sh run --dir "$PWD"
# says where it is once it answers, for example mac-lease-142233/@1
phux spawn --target mac-lease-142233/@1 --app "/Volumes/My Shared Files/work/dist/Phux.app"
```

The app opens in the VM, and its window is a tile here. You and your agents use
it like [any other](./private-displays.md). The VM's phux Server already has the
permissions that macOS asks for.

The VM connects to port 8788 of your Mac (`LEASE_HUB_PORT` names another one),
with a code that works once. So your server needs `[policy] mode = "paired"`.

## One at a time

Every subcommand waits until no other Tart VM and no CI job runs on the Mac. A
clone takes disk space only for what it writes.

## Images

You build two images once, on that Mac:

| Image | Built by | What it adds |
| --- | --- | --- |
| `phux-lease-base` | `scripts/macos-lease.sh base` | The Tahoe image of cirruslabs with SIP off (needs `vncdo`) |
| `phux-lease-golden` | `scripts/macos-lease.sh golden` | phux, its service and its permissions, without sleep or screensaver |

Build the golden image again after a phux release. SIP is off only inside these
VMs. With it on, a person has to give the permissions in System Settings.
