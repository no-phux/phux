---
group: customize
order: 9
---

# Built-in plugins

Built-in plugins ship with phux. Enable one by name or edit `config.toml`.

```toml
[builtin-plugins]
continuum = true
```

```sh
phux plugin enable continuum     # writes continuum = true
phux plugin disable continuum    # writes continuum = false (the plugin id works too)
```

Both commands request a reload. After manual edits, run `phux config reload`.
Reopen the palette to see the new actions. In the desktop app, you can also flip
built-in plugins on or off directly under **Settings › Plugins**.

Choose a [built-in plugin](../plugins/README.md) and check `phux plugin list`.
Built-ins default to off, but for `browser`, which shows web pages in tiles, and, after
phux 2.2, `opencode-talk`, which lets you chat with OpenCode. If a distro or `[[plugins]]` entry already supplies
the same ID, phux uses that copy. `phux config check` warns about unknown names.
