---
group: customize
order: 0
nav: Settings file
---

# Settings file

phux works without one. When you want to change something, put just that in a
file called `config.toml`.

For example, to use tmux's prefix key, run `phux config path` to see where the
file goes, and write this in it:

```toml
[keybindings]
prefix = "C-b"
```

Check it, then apply it:

```sh
phux config check
phux config reload
```

Your next `C-b d` detaches. [Every setting and its default](./reference/config.md)
is listed; [some wait for a restart](#when-a-change-takes-effect).

These help you look around:

```sh
phux config init        # commented copy of every default; inert until uncommented
phux config show        # merged settings in effect (--default: shipped; --layers: who set each key)
phux config keys        # every key binding and where it came from
```

## Coming from another multiplexer

`phux migrate --print` shows the prompt without starting an agent; choose
the phux prefix yourself:

```sh
phux migrate --source tmux --prefix C-b --print
phux migrate --source zellij --print
```

Without `--print`, [`phux migrate`](./reference/cli.md#phux-migrate) opens
that prompt in your coding agent to edit, check and reload the file and
report skipped bindings. Review the diff, then run `phux config keys`.
Recreate Zellij layouts in a [project recipe](./projects.md). Ghostty, Herdr
and [Rex](./lua.md) are also sources.

To import a running tmux without an agent, preview or save with `--output`
(refuses to overwrite files):

```sh
phux config import-tmux --output tmux-preview.toml && phux config check tmux-preview.toml
```

`phux config import-tmux --apply` writes `tmux-import.toml` beside your
config and prepends it to `extends`, so your own settings win; it refuses
to overwrite an earlier import. Check and reload. To undo, remove the entry
from `extends`, delete the layer, then check and reload.
[Getting started](./getting-started.md#coming-from-tmux) lists tmux
differences.

## Where it lives

`$XDG_CONFIG_HOME/phux/config.toml`, else `~/.config/phux/config.toml`;
`phux config path` prints it. No flag selects another file; set
`XDG_CONFIG_HOME` to try an isolated config.

Each process reads its own machine's file. A remote client uses its own keys,
theme, and status bar; `[defaults]`, hooks, and `[policy]` come from the
server.

`phux config init --distro starter` adds an `extends` line for the
[starter distribution](./distros.md).

## When a change takes effect

phux doesn't watch the file: run `phux config reload` or `reload-config`. A
file failing validation sends nothing. A client that can't reload keeps its
settings and shows a toast; a server refusal keeps them and exits nonzero
with the reason. An applied reload names the top-level sections that changed
since the server last loaded the file. On older servers, "reload signalled"
confirms only that the request was sent.

| Settings | Take effect |
| --- | --- |
| Key bindings, which-key, theme, status bar, `[chrome]`, `[notifications]` except `from-programs`, clipboard policy, `[[sessions]]` colours, plugin actions, panes and sidebar sections | On `phux config reload` |
| `[notifications] from-programs` | When the server starts |
| `[builtin-plugins]` | On `phux plugin enable` or `disable`; [reload after manual edits](./builtin-plugins.md) |
| `[[hooks.<event>]]`, plugin event hooks, `[[satellites]]`, `[[uplink]]` | On server reload |
| `[defaults]`: `shell`, `term`, `history-*`, `cwd-inheritance`, `fixed-cwd`, `agent-log-bytes`, `window-size`, `keep-awake` | On server reload, for what opens after it |
| `[sidebar]` layout and hosts, `mouse` | On the next attach |
| [`update.check`](./privacy.md#on-by-default) | The terminal UI checks every six hours and the desktop app once a day while it is on |
| The rest of `[defaults]`, `[policy]`, `[voice]`, `[limits]`, `[forward]`, `[[restore.program]]` | When the server starts; the reload names each one that waits |

The server and its terminal UI do nothing with
[some of these settings](./reference/config.md#what-a-20-server-does-nothing-with).
`phux config check` warns of each that you set and says what to do instead; it
still exits 0.

Replacing [hooks](./reference/hooks.md) cancels running hooks and discards
queued events even if unchanged; events during replacement are dropped.
`worktree-created` is separate: the CLI reads the file and runs the first
matching config action, if executable, then each matching plugin hook in
sequence (30 seconds each).

`phux upgrade` restarts the server in place without closing panes, picking
up start-time settings. The Settings page shows each setting's timing.

## Checking a file

`phux config check [PATH]` reports key path and source layer per finding. A
missing default file is clean; an explicit path must exist. For CI, see
[JSON report, exit codes and integer limits](./config-results.md#configuration-inputs-and-provenance).

```text
$ phux config check
sidebar.enabledd: unknown key: unknown field `enabledd`, expected one of `enabled`, `width`, ...
keybindings.prefix-table.q: unknown name: unknown action `kill-pain` (did you mean `kill-pane`?)
2 problems
```

A broken file never locks you out. Attach falls back to shipped defaults and
shows the error on the status bar; a failed reload keeps the old config, and
a server refuses to start on it. One bad binding disables only itself.

Editor completion (taplo, Even Better TOML) comes from the schema:

```toml
#:schema https://raw.githubusercontent.com/no-phux/phux/main/docs/spec/config.schema.json
```

## Layers

`extends` stacks files: shipped defaults, each extended file in order
(recursively), then the declaring file. Later wins.

```toml
extends = ["base", "work.toml"]

[status]
right-append = [{ kind = "cwd" }]
```

- An absolute path is used as written; a relative path or any `.toml` name is
  relative to the declaring file; a bare name like `base` means
  `layers/base.toml` beside it.
- Tables merge key by key. An array replaces the one beneath it; spell the
  key `<name>-append` to add instead. You can't set both in one table.

For dotfiles, keep shared settings in `layers/base.toml` and start each
machine's `config.toml` with `extends = ["base"]`. Keep `[[remote]]`,
`[[connector]]`, `[[uplink]]`, and `[[satellites]]` out of the shared layer:
`phux host add` writes them per machine, pointing at local token files.

## Built-in plugins

Use `phux plugin enable NAME` or edit [built-in plugins](./builtin-plugins.md)
in `config.toml`.

## Settings page

<kbd>C-a</kbd> <kbd>S</kbd> lists every setting with its value, default,
layer, and when it applies. Editing changes one line of `config.toml`, keeps
comments, refuses an invalid result, then reloads. <kbd>Delete</kbd> removes
your override; <kbd>C-z</kbd> undoes. A value from an extended file names
that file.

`phux config settings` prints the same list. `phux config set KEY VALUE` and
`phux config unset KEY` make the same edits from a shell or a script:

```sh
phux config set sidebar.width 32
phux config set rune.font-size 14   # the desktop app applies it by itself
phux config unset sidebar.width
phux config reload
```

<a id="rune"></a>

## Desktop app

<a id="sidebar-views"></a>
<a id="program-activity"></a>
<a id="markdown-viewer"></a>

The app's look, alerts, Markdown viewer and sidebar views have
[a page of their own](./desktop-settings.md).

## Developer mode and labs

A lab ships off, or decided for you, until ready. `[labs]` holds choices by
lab id; the server, `phux attach`, the app and CLI read the same file. Each
lab's scope (`server`, `client` or `system`) says where the choice applies.

```toml
[labs]
predictive-echo = true  # absent: the lab's default

[developer]
mode = true             # observability: the app's performance overlay
```

Labs appear in every client's Settings. Developer mode is separate:
observability for working on phux, such as the app's performance overlay.

```sh
phux config labs list            # every lab, its state and scope
phux config labs set predictive-echo on    # on, off or default
phux config labs developer on
```

Client-scoped labs apply on next attach (the app applies at once);
server-scoped ones on `phux config reload` or next server start. A removed
lab still loads; `phux config check` warns about it.

## Predictive echo

`[labs] predictive-echo` draws typing in the app before the server echoes
it; the terminal UI ignores it. It replaces `[experimental] predictive-echo`,
still read when `[labs]` leaves it unset. Unset, it is on
for another machine's terminals and off for this computer's; mobile enables
it once the round trip reaches 150 ms. After each Enter nothing is drawn
until the program echoes a key, so a password prompt never shows your
typing. Only a program that turns echo off without an Enter first could show
a guess, for up to about five seconds; nothing extra is sent.

## Tailnet owner devices

With [Tailscale](https://tailscale.com), your own devices can reach this
machine without pairing:

```toml
[policy]
mode = "paired"
tailnet-owner = true
```

A device connecting to the QUIC listener on this machine's tailnet address
gets a paired device's access when local Tailscale says it belongs to the
same user. Never on a LAN or public listener, never over WebSocket. Tagged
devices, devices shared from another tailnet, other users, and devices
presenting a client certificate still need `phux pair`. If Tailscale can't
answer, or this machine is tagged, nobody gets in this way. Connections are
audited as `tailnet:<login>` ([Security](./security.md)). Run
`phux upgrade` to apply the change.
