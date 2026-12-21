---
group: build
order: 8
---

# Private displays

On Linux, a pane can own a display on which GUI apps open unseen. Start a
command or shell with:

```sh
phux spawn --display -- CMD                         # MCP: phux_spawn with display
phux agent display run -- CMD                       # inside an existing pane
phux spawn --app NAME --headless                    # one app, same display
```

```text
CMD ──WAYLAND_DISPLAY──▶ phux socket ──first connection──▶ headless sway
    └──DISPLAY──────────▶ phux X11 socket (:20–:99) ─────▶ sway's Xwayland
                                                              │
                                                     mirrored as a `display`
                                                     surface on the pane
```

`CMD` (or your shell) runs with `WAYLAND_DISPLAY` and `DISPLAY` pointed at
sockets phux owns, and with Hyprland variables removed, so `cargo run` and the
GUI apps it starts cannot reach your screen. Nothing starts until an app
connects: the first connection starts a headless sway, mirrored from the pane
as a `display` surface; later apps share it. phux relays each connection to
sway, descriptors included. The display ends with `CMD`.

It needs sway. X11 apps reach the display through sway's Xwayland: phux holds
a free display number from `:20` to `:99` (`/tmp/.X<N>-lock` plus a socket
only you can open) and relays each connection to it. Electron apps are told
to use Wayland (`ELECTRON_OZONE_PLATFORM_HINT=wayland`), skipping that hop.
