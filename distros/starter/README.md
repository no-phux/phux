# starter

A config layer enabling the optional [first-party plugins](../../plugins/README.md).
Keys, theme, and UI defaults are unchanged. Scaffold a config with:

```sh
phux config init --distro starter
```

That writes `~/.config/phux/config.toml` with one active line:

```toml
extends = ["/absolute/path/to/distros/starter/starter.toml"]
```

followed by the fully-commented shipped defaults. From a checkout the path
points into it, so pulling updates the layer. A release writes an immutable
bundled copy under `~/.local/share/phux/`; that path keeps its revision after
an upgrade.

Already have a config? Add the `extends` line yourself (top-level, any config
file). See [configuration: layers](../../docs/config.md#layers).

The bundled name `starter` resolves in `$PHUX_DISTROS_DIR`, then
`$XDG_DATA_HOME/phux/distros` (default `~/.local/share/phux/distros`), then
the repo checkout's `distros/`. A path (`--distro ./distros/starter` or
`--distro ./distros/starter/starter.toml`) works anywhere. `--distro herdr`
still resolves: `herdr` is `starter`'s former name, kept as an alias; it is
not [Herdr](https://herdr.dev), a separate project. When the old file is
missing, `extends` entries for `distros/herdr/herdr.toml` resolve to the
starter layer beside it.

## What you get

- **Plugins, additively.** `[[plugins-append]]` wires `plugins/continuum`
  (workspace autosave/restore) and `plugins/agent-tools` (agent launch
  templates and tools) without erasing entries from your config or another
  layer. Actions appear in the command palette (`prefix Space`) as `plugin:`
  rows. To drop them, set a plain `plugins = [...]` in your config; plain
  replacement beats inherited appends. `phux plugin disable` edits only your
  own file, so it refuses a plugin this layer provides.
- **Agent identity.** `phux launch claude-code` (or `codex` / `gemini-cli`)
  opens a self-identifying pane: the template's wrapper declares its name and
  kind, then clears only its own record on exit. `phux launch --list` lists
  integrations. See
  [automatic agent identity](../../plugins/agent-tools/README.md#automatic-agent-identity).

## Overriding

Your `config.toml` merges on top of the layer, key by key:

```toml
extends = ["/absolute/path/to/distros/starter/starter.toml"]

[keybindings]
which-key-delay-ms = 800        # slow the popup back down

[theme]
accent = "magenta"              # replace one slot, keep the rest
```

`phux config show` prints the effective stack; `phux config show --layers`
says which layer set each key.

## Layout notes

Relative `manifest` paths resolve against the layer file's directory, which
lets this layer reach the `plugins/` tree beside `distros/`. If you copy
`distros/starter/` out of a checkout, copy those plugin directories too and
update the `[[plugins-append]]` paths in `starter.toml`.
