---
group: build
order: 8
---

# Private displays

`phux spawn --display -- CMD` (MCP `phux_spawn` with `display`, or `phux
agent display run -- CMD` inside a pane) gives a pane a display of its own
on Linux. CMD, or your shell, runs with `WAYLAND_DISPLAY` aimed at a socket
phux owns and with no `DISPLAY` or Hyprland variables, so a GUI app it
starts, `cargo run` included, cannot reach your screen. Nothing runs until
an app connects: the first one starts a headless sway, mirrored from the
pane as a `display` surface, and later apps share it. phux relays each
connection to sway, descriptors included. The display ends with CMD.

It needs sway. X11-only apps have no display here; apps that speak Wayland
(GTK, Qt with `XDG_SESSION_TYPE=wayland`, Electron with
`ELECTRON_OZONE_PLATFORM_HINT=wayland`, which phux sets) work. One app,
`phux spawn --app NAME --headless`, gets the same display with Xwayland.
