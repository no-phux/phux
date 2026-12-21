# phux plugin for OpenCode (Rune)

A plugin for the [OpenCode (Rune) desktop app](https://github.com/anomalyco/opencode-rune)
that puts the phux fleet beside your conversation. It targets plugin contract
1.15. The other OpenCode integration, [`@phux/opencode`](../opencode-v2/README.md),
runs inside the OpenCode CLI and reports that agent to phux; this one reads
phux from the desktop app.

## What it adds

- **A `phux` panel** (`/phux`, or "phux: Toggle fleet panel" in the palette).
  It lists every pane holding an agent with its name, kind, state, session,
  and folder, most urgent first.
- **Waiting on you**, at the top of the panel: each open question with its
  suggestions as buttons, and each [held action](../../docs/security.md#held-actions)
  with Approve (then Confirm approve) and Deny. The tab title and titlebar pill
  carry the count, and a system notification says when something new waits.
- **Jump**: press an agent row, a question's Open, or run `/phux-jump [NAME]`
  to open that phux session in a terminal tab (`phux attach NAME`). Closing
  the tab detaches; the session keeps running.
- **New session**: `/phux-new [NAME]` starts a phux session in the
  conversation's folder, named after it, and opens it.

Settings › Plugins has the phux program's path, a server socket for a server
other than your own, and the notification switch.

## Install

The app loads third-party plugins from a folder in its data directory; it has
no registry and no in-app install. The `dev`-channel builds read that folder:

```sh
git clone https://github.com/no-phux/phux
sh phux/integrations/opencode-rune/scripts/install.sh
```

This copies `plugin/` to `<data>/plugins/phux`, where `<data>` is
`~/Library/Application Support/rune-opencode` on macOS and
`${XDG_DATA_HOME:-~/.local/share}/rune-opencode` on Linux (stable and beta keep
`rune-opencode.stable` and `rune-opencode.beta`; the script installs into each
that exists, or into `RUNE_DATA_DIR` when set). Restart the app and answer
**Enable plugin "phux"?**. The app remembers the files' SHA-256, so it asks
again after every update. Running the script again replaces the copy;
`install.sh --remove` removes the plugin.

`phux` must be on the `PATH` of your login shell, or set its path in Settings ›
Plugins. With no phux server running the panel says so and does not start one;
**New session** runs `phux new`, which starts a server when none runs.

To try it without installing, or while changing it:

```sh
opencode-desktop --live --plugin-dir /path/to/phux/integrations/opencode-rune/plugin --plugin-hot
```

A folder named with `--plugin-dir` runs without the prompt and reloads when a
file is saved.

## How it talks to phux

Only through documented `--json` commands ([Build on phux](../../docs/building.md)),
each run as a process with no shell:

| For | Command |
| --- | --- |
| The fleet | `phux agent list --json` |
| Questions | `phux agent questions TARGET` for up to 32 targets per read, rotating through waiting panes and their conversations |
| Held actions | `phux approvals --json` |
| Answer a pane's question | `phux agent answer --id=ID --choice=N --json TARGET` |
| Answer a structured question | `phux agent respond-question --request-json=…` with the question's exact reference |
| Decide a held action | `phux approve --yes --json ID`, `phux deny --json ID` |
| New session, jump | `phux new --json --session=NAME --cwd=DIR`, `phux attach NAME` |

It polls every 4 seconds while a server answers, every 15 without a server, and
every 60 when `phux` is not found. A bounded question batch samples up to 32
targets per read and periodically includes all agent targets; the panel flags
unqueried targets and failed reads. Counts reflect the last known questions.
`phux watch --all` follows one server and does not replace an inventory of
current questions across linked hosts.

Answers go through phux's stale-question gate: the command names the question's
id, and phux types nothing unless the pane still asks it. The panel says "The
agent moved on" for `ask_stale` and `no_active_ask`. After
`answer_delivery_unknown` or a timeout it locks that question until phux stops
listing it, so an answer is never sent twice. A structured question is answered
only when it offers plain options; forms and questions without suggestions say
to answer in the pane.

## Security

- **The plugin has the app's full plugin rights.** OpenCode (Rune) does not
  sandbox plugins: one can read and change files, run programs, and reach the
  network. This one runs only `phux` and starts terminals that run
  `phux attach`. Read the files in `plugin/` before enabling it.
- **Agent text is untrusted.** Questions, suggestions, names, titles, and
  folders are reduced to one line of visible text (control characters,
  bidirectional overrides, and invisible marks removed, length bounded) and
  drawn as plain text, never as Markdown or links.
- **Agent text does not become commands.** A suggestion is answered by its
  position, not its text. The only agent-supplied argument is a question id,
  passed as `--id=ID` to a process without a shell. Pane addresses, approval
  ids, and session names are checked against a fixed shape first.
- **Approving takes two presses.** The first press only arms it: the card says
  who asks, the action and target, and offers **Confirm approve** and **Cancel**.
  The confirm releases the held action exactly as `phux approve --yes` does.
  The armed state belongs to that approval's id, so a reordered list cannot move
  it, and it lapses after 10 seconds or when the approval changes or leaves the
  list. Deny takes one press. Credential requests cannot be approved from the
  panel because phux requires interactive review for them; they can be denied.
- **Notifications show the first line of a question** in the system
  notification center. Turn them off in Settings › Plugins.

## Limits

- Built for plugin contract 1.15: a newer 1.x app should run it unchanged, and
  a 2.0 app will not load it.
- Jump and New session need an open conversation in a window that can start
  terminals, and the terminal runs where the app's OpenCode server runs.
  Otherwise the panel shows a toast.
- `phux attach NAME` dials a host registered under that name with
  `phux host add` before a local session of the same name, as in a shell. Set
  the socket in Settings › Plugins to force the local server.
- Structured (ACP) questions and held actions are tested against recorded
  documents, not a live agent.
- macOS and Linux only, as phux is.

## Develop

```sh
npm --prefix integrations/opencode-rune run gates   # syntax checks and node --test
just integration-check opencode-rune                # the same, as CI runs it
```

The tests load both halves under a stand-in host (`test/host.js`) against
recorded phux output. To type-check against the app's generated contract, point
at a checkout of it (needs `tsc` on `PATH`):

```sh
RUNE_PLUGINS=/path/to/opencode-rune/plugins npm --prefix integrations/opencode-rune run typecheck
```

To see it in the app, build the app and pass `--plugin-dir` as above;
`--plugin-index` prints what the plugin contributed.
