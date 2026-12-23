# Plugin UI in the phux app

A plugin can draw in the app window — sidebar sections, title bar items,
palette commands and one panel — in JavaScript like an OpenCode plugin
(`define(ctx => ctx.Add…)` with `@rune/ui` elements). Each runs in a confined
[rune-psychoscript](https://github.com/anomalyco/rune) engine; saving reloads
it in place.

Desktop lab only: `cargo build --features plugin-ui` plus `[labs] plugin-ui =
true`. Phone and iOS builds omit the engine ([Phones](#phones)). Manifest side:
[docs/plugins.md](../../docs/plugins.md#in-app-ui).

```text
loader thread (poll stamps, ≤ 4/s) ──▶ Found bundle + hash
                                         │
                  trust: folder + grants + hash match?
                    ├─ no ──▶ prompt sheet (Turn on / Not now)
                    └─ yes ─▶ confined JS VM (capability-checked services)
                                   │ render / gesture asks
                             window draws under its own chrome;
                             asks apply after the entry returns
```

## A first plugin

[`examples/plugins/agent-board`](../../examples/plugins/agent-board/README.md)
is the worked example: agents in the sidebar, a title-bar count opening a
panel, a palette command, hot state and an action. Its manifest:

```toml
id = "com.phux.demo.agent-board"
name = "Agent board"
version = "0.1.0"
min_phux_version = "0.0.2"
description = "This session's agents in the desktop app's sidebar, with a count in the title bar."
platforms = ["linux", "macos"]

[ui]
entry = "ui.js"
contract = "0.2"
capabilities = ["panes.read", "panes.focus", "actions.run"]

[[actions]]
id = "inspect"
title = "Print the agent board's action context"
description = "Prints what a press on the board passes an action; read it with phux plugin log."
contexts = ["pane"]
command = ["sh", "scripts/inspect.sh"]
```

`ui.js` registers `ctx.AddSidebarSection({ id, title, render })` from
`Panes.List()`, using `ui.col`/`ui.row`/`ui.text` with `onPress` calling
`Panes.Focus(pane.id)` and `Actions.Run("inspect")`. `phux plugin link
examples/plugins/agent-board`, turn on `[labs] plugin-ui`, allow the prompt;
saving `ui.js` redraws within a quarter second (the loader polls file stamps
every 250 ms).

## What a script can use

| Name | What it does |
| --- | --- |
| `require("@phux/plugin")` | `define(setup)` (also `defineWindow`), `contract` |
| `require("@phux/ui")` | Rune's `@rune/ui` elements: `col`, `row`, `text`, `box`, `hex`… |
| `@opencode/plugin`, `@opencode/ui` | the same two modules, so OpenCode-shaped code loads |
| `require("./file")` | another `.js` or `.json` file in the plugin folder |
| `ctx.AddSidebarSection({ id, title, render })` | section under an app heading naming the plugin; ≤ 4 per plugin, 240 pt high |
| `ctx.AddStatusItem({ id, render })` | title bar item, clipped to 22 pt high; ≤ 2 |
| `ctx.AddCommand({ id, title, run })` | palette row; picking it is a press; ≤ 16 |
| `ctx.AddPanel({ id, title, render })` | panel in an app sheet naming the plugin; ≤ 1 |
| `ctx.OpenPanel()`, `ctx.ClosePanel()` | open from a press, applied after it returns; close from anywhere |
| `ctx.BindHotState(save, load)` | state carried across reloads |
| `ctx.GetService("Panes")` | `List()` (`panes.read`), `Focus(id)` (`panes.focus`) |
| `ctx.GetService("Actions")` | `List()` and `Run(id)` (`actions.run`) |
| `ctx.GetService("Storage")` | `Get`, `Set`, `Delete`, `Keys` (`storage`) |
| `task`, `setTimeout`, `console` | timers and the plugin's log |

`Panes.List()` gives the selected session's terminals, each `{ id, session,
index, window, title, cwd, exit, agent, state, focused }`: what a `[[sidebar]]`
format reads, never screen, scrollback or input. The sidebar band holds four
sections total (`[[sidebar]]` plus `[ui]`); a plugin section draws at most
240 points high. Named colours follow the theme: `text`, `text-secondary`,
`faint`, `hover`, `press`, `selected`, `separator`, `accent`, `needs-you`,
`working`, `failed`.

## Storage

With `storage`, a plugin keeps string keys and JSON values across reloads and
launches (`Set` with `null`/`undefined` deletes). The app keeps it in
`sh.phux.rune.plugin-ui.storage/prefs.json` in its config folder, one entry per
plugin id; scripts name keys, never files, and reach only their own entry.
Caps: key 1–128 bytes, value ≤ 16 KiB JSON, ≤ 256 keys and 64 KiB total per
plugin; past a cap `Set` throws and nothing changes. Writes land within a
second and on window close. Turning a plugin off keeps stored data.

## Turning a plugin on

Nothing runs before you allow it. The app asks in its own sheet:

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

With no capabilities it reads "It asks for nothing more." The sheet denies by
default: Escape, scrim and **Not now** decline; only **Turn on** or ⌘↩
(Ctrl+Return off Mac) allows; plain Return/Space on a focused button does
nothing.

Answers live in `sh.phux.rune.plugin-ui/prefs.json` in the app's config folder
(not `config.toml`, which plugin build steps could write), per plugin id:
folder, capabilities and the SHA-256 of `[ui]` plus every script. Installed
plugins ask again when any changes. Linked plugins (`phux plugin link`, outside
the installed plugins folder) are trusted for folder/capabilities, so saves
reload without asking; a new capability still asks. **Not now** lasts until
quit. **Turn Off … in the Window** in the palette stops the plugin and forgets
the answer.

## Panels

A panel is a sheet over the window: app-drawn frame, title with "from" and the
plugin's name, close and foot; the plugin draws the body clipped to 480 points.
`ctx.OpenPanel()` works only inside a gesture (press/key on plugin-drawn
content or its palette command) and applies after that entry returns, so it
never takes the keyboard on its own. Escape, close, scrim and
`ctx.ClosePanel()` close it, as does the plugin stopping. One panel at a time;
the prompt and log sheets come first.

## Its log

**Show {name}'s Log** in the palette opens a sheet with `console.log/warn/error`
output, engine warnings/errors (unknown element prop, thrown entry) and, when
stopped, the whole reason first. It keeps the newest 64 lines, each cut at 1000
characters, for this run only (nothing on disk). Only the person opens it; a
script cannot.

## Limits

- Files: regular `.js`/`.json` under the plugin folder, never following
  symlinks, hidden names skipped; ≤ 64 files, 256 KiB each, 1 MiB total; walk
  bounded to 4096 entries and depth 8.
- Each entry (setup, render, press, timer) ≤ 50 ms and ≤ 16 MiB heap. Past
  either, the plugin stops with a sidebar card; **Reload** starts it again
  while the window keeps running. A save restarts a stopped plugin too, until
  its third stop in one run: then it stays off and the card says so until
  **Reload**.
- Unknown element props warn in the log.
- Plugins run only with the lab on in a desktop window (not phone/embedded iOS);
  facts are the selected session's panes on the current connection and every
  request revalidates that authority.

## Security model

The threat is a hostile or buggy script and the person it might fool; the tier
adds no authority.

- **No way out of the engine.** PsychoScript has no file system, network,
  process, `eval`, `Function` or dynamic `import`; `require` reaches only
  plugin files and the host modules above. Everything else is a service behind
  a capability.
- **Only what the window shows.** `panes.read` copies the sidebar facts each
  poll; the engine never holds the connection, token or pane contents.
- **Only from a press.** `Panes.Focus`, `Actions.Run` and `OpenPanel` work only
  in a person-caused entry (pointer press or key on plugin-drawn content, or
  its palette command); setup, render, hover, scroll and timer are refused.
  Last `Focus` wins; one `Run` per press.
- **Only its own actions.** `Actions.Run(id)` names one of the plugin's own
  `[[actions]]`, run by the palette's out-of-process runner (scrubbed env,
  unusable `PHUX_SOCKET`, 30 s limit) with `"source": "rune_plugin"` in
  `PHUX_ACTION_CONTEXT`. Trust is the manifest's.
- **Only its own store.** `Storage` uses the window-supplied plugin id entry;
  keys are strings, caps bound size. It is plain JSON in preferences any
  program can read — no secrets.
- **No spoofing.** The app draws section headings with the plugin name, clips
  content, keeps plugin content out of prompts, renders log lines as plain mono
  text under an app title, and names the plugin on panel sheets.
- **Runaway code is contained** by the limits above.

`src/features/plugins/ui/on/tests/` proves each claim with probe scripts:
`require` of `fs`, `child_process`, outside/absolute files; `fetch`,
`XMLHttpRequest`, `WebSocket`; `process`, `Deno`, `Bun`; `eval`, indirect
`eval`, `Function`, `import()`; unknown and ungranted services, `Focus` at
setup/timer/hover; another plugin's action and a second `Run` per press;
`OpenPanel` at setup/timer/hover and a second panel; `Storage` ungranted, past
caps, and another plugin's store; spin/allocation loops; a third stop holding
until card reload; plus prompt, trust hash, reloads and log.

Not covered: an assistive-technology invoke counts as no gesture (Rune's event
carries neither press point nor key), so it can't focus or run.

## Phones

App Store rules forbid downloading/executing code that adds features (the HTML5
exception covers WebKit, not a native interpreter drawing native UI). The
dependency is declared only for Linux/macOS (`Cargo.toml`) and compiled only
there with the feature (`src/features/plugins/ui/mod.rs`); elsewhere `off.rs`
answers every seam as a build without it.

## Size and build time

`plugin-ui` adds the PsychoScript engine crates and a relink to release
builds; debug/test builds add them once. Package with `--features plugin-ui` or
`PHUX_RUNE_FEATURES=plugin-ui`.

## Upstream asks

- `ScriptOptions::around` could pass the event kind instead of inferring a
  gesture from `Tx::press_point`/`Tx::by_keys`, so assistive invoke counts.
- `Sources::from_dir` follows symlinks with no caps; phux reads files itself
  (`files.rs`).
- The `watch` feature's `notify` is CC0-1.0, refused by `deny.toml`; phux polls
  stamps instead.
