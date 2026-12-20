# Plugin UI in the phux app

A plugin can draw inside the app's window: sidebar sections, title bar
items, palette commands and a panel of its own, written in JavaScript the
way an OpenCode plugin is (`define(ctx => ctx.Add…)` with `@rune/ui`
elements). Each plugin runs in its own confined engine
([rune-psychoscript](https://github.com/anomalyco/rune)) inside the app,
and a save reloads it in place.

It is a lab, on the desktop only: a build with the `plugin-ui` cargo
feature (`cargo build --features plugin-ui`) runs it while
`[labs] plugin-ui = true`. The phone and iOS builds leave the engine out
(see [Phones](#phones)). The manifest side is in
[docs/plugins.md](../../docs/plugins.md#in-app-ui).

## A first plugin

[`examples/plugins/agent-board`](../../examples/plugins/agent-board/README.md)
is the worked example: this session's agents in the sidebar, a count in
the title bar that opens a panel, a palette command, hot state and an
action. Its `phux-plugin.toml`:

```toml
id = "com.phux.demo.agent-board"
name = "Agent board"
version = "0.1.0"
min_phux_version = "0.0.2"

[ui]
entry = "ui.js"
contract = "0.2"
capabilities = ["panes.read", "panes.focus", "actions.run"]

[[actions]]
id = "inspect"
title = "Print the agent board's action context"
command = ["sh", "scripts/inspect.sh"]
```

The heart of `ui.js`:

```js
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");

module.exports = plugin.define((ctx) => {
  const Panes = ctx.GetService("Panes");
  const agents = () => Panes.List().filter((pane) => pane.agent);
  ctx.AddSidebarSection({
    id: "agents",
    title: "Agents",
    render() {
      return ui.col({ w: "full", gap: 2 }, agents().map((pane) =>
        ui.row({ key: `agent-${pane.index}`, w: "full", h: 24, px: 8, hover: "hover",
                 onPress() { Panes.Focus(pane.id); } },
               [ui.text(`${pane.agent} · ${pane.state}`, { size: 12, color: "text" })])));
    },
  });
});
```

`phux plugin link examples/plugins/agent-board`, turn on
`[labs] plugin-ui`, and the app asks whether to turn it on. Save `ui.js` and
the section redraws within a quarter second.

## What a script can use

| Name | What it does |
| --- | --- |
| `require("@phux/plugin")` | `define(setup)` (also `defineWindow`), `contract` |
| `require("@phux/ui")` | Rune's `@rune/ui` elements: `col`, `row`, `text`, `box`, `hex`… |
| `@opencode/plugin`, `@opencode/ui` | the same two modules, so OpenCode-shaped code loads |
| `require("./file")` | another `.js` or `.json` file in the plugin folder |
| `ctx.AddSidebarSection({ id, title, render })` | a section under a heading the app draws with the plugin's name; at most 4 per plugin |
| `ctx.AddStatusItem({ id, render })` | an item in the title bar, clipped to 22 points high; at most 2 |
| `ctx.AddCommand({ id, title, run })` | a palette row; picking it is a press |
| `ctx.AddPanel({ id, title, render })` | a panel in a sheet the app draws, the plugin's name beside its title; at most 1 |
| `ctx.OpenPanel()`, `ctx.ClosePanel()` | open it, only from a press; close it, from anywhere |
| `ctx.BindHotState(save, load)` | state carried across a reload |
| `ctx.GetService("Panes")` | `List()` with `panes.read`, `Focus(id)` with `panes.focus` |
| `ctx.GetService("Actions")` | `List()` and `Run(id)` with `actions.run` |
| `ctx.GetService("Storage")` | `Get(key)`, `Set(key, value)`, `Delete(key)`, `Keys()` with `storage` |
| `task`, `setTimeout`, `console` | timers and the plugin's log |

`Panes.List()` gives the selected session's terminals, each
`{ id, session, index, window, title, cwd, exit, agent, state, focused }`:
what a `[[sidebar]]` format reads, never a screen, scrollback or input.

The sidebar's band holds four sections, `[[sidebar]]` and `[ui]`
together; a plugin section draws at most 240 points high. Colours are
named, never hex, when they should follow the theme: `text`,
`text-secondary`, `faint`, `hover`, `press`, `selected`, `separator`,
`accent`, `needs-you`, `working`, `failed`.

## Storage

With `storage`, a plugin keeps a little data of its own across reloads
and launches: string keys, JSON values (`Set` with `null` deletes). The app
keeps it in its preferences area
(`sh.phux.rune.plugin-ui.storage/prefs.json` in its config folder), one
entry per plugin id; a script names keys, never a file, and reaches only
its own entry. A key is 1 to 128 bytes, a value at most 16 KiB as JSON,
and a plugin at most 256 keys and 64 KiB in all; past a cap, `Set` throws
and nothing changes. A change is written within a second and when the
window closes. Turning a plugin off keeps what it stored.

## Turning a plugin on

Nothing in a plugin runs until you allow it. The app asks, in a sheet that
is its own chrome:

> **Turn on a plugin in the window?**
> Agent board 0.1.0
> ~/src/board
> It can draw in the sidebar, the title bar and the palette. Its script can't
> read your files, reach the network or start programs.
> It also asks to:
> • See this session's pane titles, folders and agent states
> • Show a pane when you press something it drew
> • Run its own actions, which are programs, when you press something it drew
> • Keep up to 64 KB of its own data in the app's preferences
>
> [Not now] [Turn on]

With no capabilities the list reads "It asks for nothing more." The sheet
denies by default: Escape, the scrim and **Not now** decline, and only a
press on **Turn on** or ⌘↩ (Ctrl+Return off the Mac) allows; a plain
Return or Space on a focused button does nothing.

The app keeps the answer in its own preferences
(`sh.phux.rune.plugin-ui/prefs.json` in its config folder, not
config.toml, which a plugin's build steps could write), per plugin id: the
folder, the capabilities and a SHA-256 of the `[ui]` table and every
script. An installed plugin asks again when any of them changes. A linked
plugin (`phux plugin link`, any folder outside phux's installed plugins)
is trusted for its folder and capabilities, so a save reloads without
asking; a new capability still asks. **Not now** holds until the app quits.
**Turn Off … in the Window** in the palette stops the plugin and forgets
its answer.

## Panels

A panel is a sheet over the window: the app draws its frame, the panel's
title with "from" and the plugin's name beside it, its close and its foot,
and the plugin draws the body, clipped to 480 points. `ctx.OpenPanel()`
works only inside a gesture (a press or key on something the plugin drew,
or its palette command) and takes effect when that entry returns, so a
panel never takes the keyboard on its own. Escape, the close, a press on
the scrim and `ctx.ClosePanel()` close it; so does the plugin stopping.
One panel shows at a time, and the app's prompt and a log come before it.

## Its log

**Show {name}'s Log** in the palette opens a sheet with what the plugin
wrote with `console.log`, `console.warn` and `console.error`, the engine's
warnings and errors (an unknown element prop, an error an entry threw),
and, when it stopped, the whole reason first. It keeps the newest 64
lines, each cut at 1000 characters, for this run only: nothing is written
to disk. Only the
person opens it; a script has no way to.

## Limits

- Files: regular `.js` and `.json` files under the plugin folder, read
  without following a symlink (one is skipped, wherever it points), hidden
  names skipped; at most 64 files, 256 KiB each, 1 MiB together.
- Each entry into a plugin (setup, a render, a press, a timer) may run
  50 ms, and the plugin may hold 16 MiB. Past either, that plugin stops
  with a card in the sidebar, and **Reload** starts it again; the window
  keeps running. A save starts a stopped plugin again too, until its third
  stop in one run: from then it stays off, and the card says so, until you
  press **Reload** on the card.
- An unknown element prop is a warning in the plugin's log.
- Plugins run while the window is connected to a server: their facts are
  that server's panes.

## Security model

The threat is a plugin's script, whether hostile or buggy, and the person
it might fool. The tier adds no authority:

- **No way out of the engine.** PsychoScript has no file system, network,
  process, `eval`, `Function` or dynamic `import`; `require` reaches only
  the plugin's own files and the host modules above. Everything else the
  window offers is a service behind a capability.
- **Only what the window shows.** `panes.read` gives the facts the sidebar
  already draws, copied in each poll. The engine never holds the server
  connection, a token or a pane's contents.
- **Only from a press.** `Panes.Focus` and `Actions.Run` work only inside
  an entry the person caused: a pointer press or a key on something the
  plugin drew, or its palette command. Setup, a render, a hover, a scroll
  and a timer are refused, so a plugin can't steer the window on its own.
  The last `Focus` of a press wins; one `Run` per press.
- **Only its own actions.** `Actions.Run(id)` names one of the plugin's own
  `[[actions]]`, run by the same out-of-process runner as the palette
  (scrubbed environment, an unusable `PHUX_SOCKET`, a 30 s limit) with
  `"source": "rune_plugin"` in `PHUX_ACTION_CONTEXT`. Their trust is the
  manifest's today.
- **Only its own store.** `Storage` reads and writes the entry kept under
  the plugin's id, which the window supplies; keys are strings, never paths,
  and the caps bound what it can fill. The store is plain JSON in the app's
  preferences: any program you run, an action included, can read it, so it
  is no place for a secret.
- **No spoofing.** The app draws every section's heading with the plugin's
  name, clips its content, and never puts plugin content in the prompt. Its
  log sheet shows the plugin's lines as plain mono text under a title the app
  writes, and a panel's sheet names the plugin beside its title.
- **Runaway code is contained** by the limits above.

`src/features/plugins/ui/on/tests/` proves each claim against a probe
script: `require` of `fs`, `child_process`, a file outside the folder and
an absolute path; `fetch`, `XMLHttpRequest`, `WebSocket`; `process`, `Deno`,
`Bun`; `eval`, indirect `eval`, `Function`, `import()`; an unknown service,
an ungranted one, `Focus` at setup, from a timer and from a hover;
another plugin's action, a second `Run` in one press; `OpenPanel` at
setup, from a timer and from a hover, and a second panel; `Storage`
ungranted, past each cap, and another plugin's store; a spin and an
allocation loop; a third stop holding the plugin off until its card
reloads it.

Not covered: an assistive technology's invoke on a plugin control counts
as no gesture (Rune's event carries neither a press point nor a key), so
it can't focus or run.

## Phones

Apple's App Review Guideline 2.5.2 forbids an app downloading or running
code that adds features, and 4.7's exception covers HTML5 in WebKit, not a
native interpreter driving native UI. So the dependency is declared only
for Linux and macOS (`Cargo.toml`), and the tier compiles only there with
the feature on (`src/features/plugins/ui/mod.rs`); elsewhere `off.rs`
answers every seam as the window without it.

## Size and build time

Release `phux-rune` on an Apple-silicon Mac (December 2026), binary
stripped of local symbols:

| Build | Binary | Release build |
| --- | --- | --- |
| default | 64.6 MB | 164 s, dependencies already cached |
| `--features plugin-ui` | 71.8 MB (+7.2 MB, +11%) | 87 s more after the default build: the engine's crates and a relink |

Debug builds and `cargo test` add the same crates once.

## Upstream asks

- `ScriptOptions::around` wraps a press, a hover and a list's visible rows
  alike, and the event kind is `pub(crate)`; Rune tells a gesture by
  `Tx::press_point` and `Tx::by_keys`. Passing the kind would let an
  assistive technology's invoke count as a press.
- `Sources::from_dir` follows symlinks and has no caps; Rune reads files
  itself (`files.rs`).
- The `watch` feature's `notify` is CC0-1.0, which `deny.toml` refuses;
  Rune polls file stamps.
