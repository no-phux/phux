# starter

A config layer enabling the optional [first-party plugins](../../plugins/README.md).
Keys, theme, and UI defaults are unchanged. Install from a phux checkout:

```sh
phux config init --distro starter
```

That scaffolds `~/.config/phux/config.toml` with one active line:

```toml
extends = ["/absolute/path/to/distros/starter/starter.toml"]
```

followed by the fully-commented shipped defaults. The layer stays in the
checkout, so updates to it apply to every config that extends it.

Already have a config? Add the `extends` line yourself (top-level, any
config file). See [configuration: layers](../../docs/config.md#layers).

The bundled name `starter` resolves through, in order: `$PHUX_DISTROS_DIR`,
`$XDG_DATA_HOME/phux/distros` (default `~/.local/share/phux/distros`),
then the repo checkout's `distros/` directory. A path (`--distro
./distros/starter` or `--distro ./distros/starter/starter.toml`) works from
anywhere. `--distro herdr` still resolves. `herdr` is the former name
of phux's `starter` config layer, kept as an alias so existing configs
keep loading. It is not [Herdr](https://herdr.dev), a separate project.
The loader resolves existing `extends` entries for
`distros/herdr/herdr.toml` to the sibling starter layer when the old file
is missing.

## What you get

- **Plugins, additively.** `[[plugins-append]]` wires
  `plugins/continuum` (workspace autosave/restore) and
  `plugins/agent-tools` (agent launch templates and tools) without erasing
  plugin entries from your own config or another layer. Their actions appear in
  the command palette (`prefix Space`) as `plugin:` rows. To drop them,
  assign a plain `plugins = [...]` in your config - replacement wins over
  inherited appends. `phux plugin disable` edits only your own file, so it
  refuses a plugin this layer provides.
- **Agent identity.** `phux launch claude-code` (or `codex` / `gemini-cli`)
  opens a self-identifying pane. The template's wrapper declares its name
  and kind, then clears only its own record on exit. `phux launch --list`
  lists the available integrations. See
  [automatic agent identity](../../plugins/agent-tools/README.md#automatic-agent-identity)
  for manual activation and lifecycle reporting.

## Overriding

Your `config.toml` merges on top of the layer, key by key:

```toml
extends = ["/absolute/path/to/distros/starter/starter.toml"]

[keybindings]
which-key-delay-ms = 800        # slow the popup back down

[theme]
accent = "magenta"              # replace one slot, keep the rest
```

`phux config show` prints the effective result of the whole stack, and
`phux config show --layers` says which layer set each key.

## Layout notes

Relative `manifest` paths in a layer resolve against the layer file's
own directory, which is what lets this layer reference the sibling
`plugins/` tree. If you copy `distros/starter/` out of a phux
checkout, copy those plugin directories too and update the
`[[plugins-append]]` paths in `starter.toml`.
