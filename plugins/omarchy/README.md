# Omarchy

Fits phux into an [Omarchy](https://omarchy.org) desktop. It is off and does
nothing until you run its command, which works without turning it on:

```sh
phux omarchy setup --dry-run     # says what it would change
phux omarchy setup
phux omarchy status
phux omarchy remove
```

[What `setup` changes](../../docs/distros.md#omarchy), and how to keep changes
of your own.

`phux plugin enable omarchy` also puts the four actions into the palette.

| File | What it is |
| --- | --- |
| `omarchy.toml` | The distro layer: keys as in Omarchy's tmux, and the theme |
| `hypr/` | The blocks for Hyprland, in Lua and in its older language |
| `menu.rows` | The rows for Omarchy's menu |
| `theme-hook` | Runs after every change of Omarchy's theme |
| `scripts/omarchy.sh` | Puts all of them in place and takes them out again |

`{PHUX}` in them becomes the path of the phux that runs `setup`.
