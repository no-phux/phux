# Agent board

A plugin that draws in the desktop app's window ([plugin UI](../../../clients/rune/PLUGIN_UI.md)):
a sidebar section listing this session's agents and their states, a count
in the title bar that opens a panel of every agent and its folder, and a
palette command, **Show the Next Agent**.

- [phux-plugin.toml](./phux-plugin.toml) declares the `[ui]` table and asks
  for three capabilities: read the panes, show one, and run the plugin's own
  action.
- [ui.js](./ui.js) adds the section, the title bar item, the panel and
  the command.
  Pressing an agent shows its pane; the command walks through them, and
  where it got to survives a save (`ctx.BindHotState`).
- [states.js](./states.js) names each state and picks the window colour it
  reads in.
- Pressing **Print the action context** runs the `inspect` action,
  [scripts/inspect.sh](./scripts/inspect.sh), which prints what the press
  passed it. `phux plugin log` shows the output.

From a phux checkout, with a desktop app build that has the `plugin-ui` feature:

```sh
phux plugin validate examples/plugins/agent-board
phux plugin link examples/plugins/agent-board
```

Turn on `[labs] plugin-ui`, and the app asks whether to turn the board on.
A linked plugin reloads when you save a script.
