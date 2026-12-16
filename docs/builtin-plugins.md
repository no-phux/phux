---
group: customize
order: 9
---

# Built-in plugins

Built-in plugins are compiled into the `phux` binary: nothing to download
or install. Each one is switched by its short name under
`[builtin-plugins]` in `config.toml`:

```toml
[builtin-plugins]
continuum = true
```

```sh
phux plugin enable continuum     # writes continuum = true
phux plugin disable continuum    # writes continuum = false (the plugin id works too)
```

Both commands ask the running server and attached clients to reload.
Reopen the command palette to see the updated actions. If you edit
`config.toml` by hand, run `phux config reload`. If the bundle hasn't
been written yet, use `phux plugin enable NAME` to publish it first.

| Name | Default | Plugin |
| --- | --- | --- |
| `agent-stats` | off | [agent-stats](../plugins/agent-stats/README.md) |
| `agent-tools` | off | [agent-tools](../plugins/agent-tools/README.md) |
| `continuum` | off | [continuum](../plugins/continuum/README.md) |
| `usage` | off | [usage](../plugins/usage/README.md) |

phux materializes its bundle into an immutable snapshot under
`~/.local/share/phux/plugins/revisions/` when the server starts or
`phux plugin enable` runs, and loads each switched-on plugin from there.
A built-in appears in `phux plugin list` as an ordinary plugin. If a
`[[plugins]]` entry or distro already lists the same plugin id, that entry
wins and the built-in is not loaded twice. A name phux does not ship is a
`phux config check` error and loads nothing. For a minimal
plugin to copy, see the [theme example](../examples/plugins/theme-pack/README.md).
