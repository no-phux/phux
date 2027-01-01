---
group: customize
order: 6
nav: Switch distributions
---

# Distributions

A distro sets defaults, plugins and optional agent instructions; your
`config.toml` overrides them. If switching has no visible effect, run
`phux config show --layers`.

<a id="included-distros"></a>

## Choose and switch

```sh
phux config distro list
phux config distro use starter     # a bundled name, layer file, or distro directory
phux config distro current
phux config distro off             # removes only the managed selection
phux config reload
```

`use` validates the stack before writing and keeps comments, settings, and
other `extends` entries. It edits files only; usual
[timing](./config.md#when-a-change-takes-effect) applies, and a running
agent conversation keeps its loaded instructions.

Names resolve in `$PHUX_DISTROS_DIR`, then `$XDG_DATA_HOME/phux/distros`
(or `~/.local/share/phux/distros`), then a dev binary's checkout. `starter`
ships in every release. Phux materializes bundled files under
`~/.local/share/phux/` on first use and selects a fresh revision when the
version changes; existing absolute paths keep their revision. `herdr` remains
an alias for `starter` in CLI selections and existing configs.

| Distro | Adds |
| --- | --- |
| `starter` | Workspace autosave and restore; agent launch templates |

## Write a distro

A distro is an ordinary [config layer](./config.md#layers) at
`distros/NAME/NAME.toml`:

```toml
extends = ["../starter/starter.toml"]

[theme]
accent = "#a6f750"

[[plugins-append]]
manifest = "phux-plugin.toml"
```

Paths resolve against the layer's directory. Use `plugins-append` to add to
other layers' plugins. Check the layer with `phux config check PATH`, and its
plugin manifests with `phux plugin validate MANIFEST`.

A distro is trusted local code running as you. An agent distro may add
instructions and skills, but must not overwrite global harness settings,
change permission policy, copy credentials, or install tools.

## Omarchy

[Omarchy](https://omarchy.org) is an Arch Linux and Hyprland desktop.
`phux omarchy setup` (safe to rerun; `--dry-run` previews) fits phux into it:

- Selects an `omarchy` distro layer with Omarchy's tmux keys (prefix
  <kbd>Ctrl</kbd> <kbd>Space</kbd>); an earlier distro stays underneath.
- Follows Omarchy's current theme unless your config picks one, and adds a
  `theme-set` hook running `phux config reload` on each switch.
- Rebinds <kbd>Super</kbd> <kbd>Ctrl</kbd> <kbd>Return</kbd> (open phux) and
  <kbd>Super</kbd> <kbd>Ctrl</kbd> <kbd>K</kbd> (list keys), tags the desktop
  app as a terminal for Omarchy's copy/paste, and starts the phux server with
  the desktop session so panes reach the Wayland clipboard even when you
  first attach over SSH.
- Adds Install › AI › Phux and Learn › Phux to Omarchy's menu (Omarchy 4+).

Hyprland and menu edits use marked blocks naming the phux binary by full
path; nothing outside them changes. If you move the binary, rerun setup.
`phux omarchy status` shows installed parts; `phux omarchy keys` prints every
key in effect. The command comes from a [plugin](../plugins/omarchy/README.md)
that ships with phux, and needs no turning on.

Setup rewrites the layer, so put changes in `config.toml`, which wins:

```toml
[keybindings.prefix-table]
"q" = "next-attention"

[theme]
surface = "#1a1b26"    # an opaque bar and sidebar instead of the terminal background
```

To follow Omarchy's theme after picking another:
`phux theme set --file ~/.local/state/omarchy/current/theme/colors.toml`.
The desktop app follows Omarchy's theme by default.

`phux omarchy remove` restores your previous distro and theme selection and
deletes the hook, layer, marked blocks, and menu rows; the app stays
installed.
