---
group: build
order: 8
---

# Private displays

`phux spawn --display -- CMD` (MCP `phux_spawn` with `display`, or `phux
agent display run -- CMD` inside a pane) gives a pane a display of its own
on Linux. CMD, or your shell, runs with `WAYLAND_DISPLAY` and `DISPLAY`
aimed at sockets phux owns and with no Hyprland variables, so a GUI app it
starts, `cargo run` included, cannot reach your screen. Nothing runs until
an app connects: the first one starts a headless sway, mirrored from the
pane as a `display` surface, and later apps share it. phux relays each
connection to sway, descriptors included. The display ends with CMD.

It needs sway. X11 apps reach the display through sway's Xwayland: phux
holds a free display number from `:20` up (its `/tmp/.X<N>-lock` and a
socket only you can open) and relays each connection to it. Electron is
told to use Wayland (`ELECTRON_OZONE_PLATFORM_HINT=wayland`), skipping
that hop. One app, `phux spawn --app NAME --headless`, gets the same
display.
