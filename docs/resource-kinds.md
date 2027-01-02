---
group: build
order: 6
---

# More than terminals

What phux holds is a **block**. A terminal is one kind of block, and phux treats
all kinds alike: any block can be a tile, share a tab with others, be stacked,
moved, named, closed and watched. The program that makes a kind is its
**creator**.

| Block | Creator | How to open one |
| --- | --- | --- |
| A terminal | `phux.terminal` | `phux spawn -- COMMAND` |
| An agent's conversation | `phux.agent` | It comes with [the agent](./agents.md) |
| A web page, or HTML | `sh.phux.page` | `phux show localhost:3000`, `phux show report.html` |
| A text or a picture | `sh.phux.document` | `phux show plan.md` |
| A program with windows | `sh.phux.window` | `phux spawn --app NAME` ([Linux](./private-displays.md)) |
| Yours | The name you choose | [Write a creator](./creators.md) |

`phux ls --json` names the `creator` and `flavor` of each block.

## Show a file or a page

```sh
phux show plan.md                                  # beside this pane
phux show localhost:3000
make-report | phux show - --name report --type md
phux show --follow notes.md                        # again at each change, until Ctrl-C
```

Markdown, text, JSON, SVG, PNG, JPEG, GIF, WebP and HTML can be shown, up to
4 MiB. The same command again shows what is there now in the same tile;
`--new` opens another. An agent does this to show you a plan or a report, and
over MCP it is `phux_show`.

`phux show` reads the file and sends what is in it. The server never learns its
name, so this works for a session on another computer too. Up to 1 MiB is kept
with the tile and is there after a restart. Of anything larger `phux show` says
that it is not.

HTML that is shown has no network: only what is in the file is there, and the
tile says which computers it asked for. `--network` lets it out, to `localhost`
and to devices near the server as well. An address is a page of the web like any
other. Both, and SVG, need a plugin that opens them, such as the one for
[web pages](./creator-tiles.md#web-pages) that ships with phux, and what that
needs where the server runs. Texts and other pictures need none.

### terminal-browser

[terminal-browser](https://terminal-browser.com/) draws a web page in the
terminal that it is started in. Install it yourself, and in a pane it works as
it does elsewhere, `--split` included:

```sh
terminal-browser open localhost:3000
terminal-browser open ./plan.html --split right --size 0.4
```

It finds phux by `TERMINAL_BROWSER_TERMINAL_SOCKET`, which only you can use, on
that computer. What it does counts as done by the pane that it runs in. It can't
move your focus, as each of your devices has its own.

## Publish your own kind

A creator is any program that writes and reads JSON lines:

```sh
phux creator run -- ./your-program
```

It says what its blocks show, what can be done with them, and which right each
of that takes. [Write a creator](./creators.md) has a whole example, and
[a tile that takes keys](./creator-tiles.md) is about pictures and input, and
[a document that acts](./creator-documents.md) about text with links and buttons. What a
block shows reaches a viewer in one of three ways:

| `delivery` | For | When a viewer is slow |
| --- | --- | --- |
| `stream` | A picture and every change after it, such as a terminal | It gets a new picture |
| `log` | Records in order, such as a conversation | It is told which are missing |
| `snapshot` | The newest value, such as a page's picture | It misses the steps between |

## Read and use a page

```sh
phux agent tree snapshot @7                    # its controls and text
phux agent surface snapshot @7 --out page.png  # its picture
phux agent tree click @7 --name "Sign in"
phux agent page navigate @7 https://example.com
```

`phux agent page` also has `click`, `type`, `key`, `scroll`, `drag`, `paste`
and `copy`. MCP has the same as `phux_tree_*`, `phux_surface_snapshot`,
`phux_click_element` and `phux_document_*` ([parity](./reference/parity.md)). They
work on any block whose creator declares the same methods. Prefer the tree: it
says what a control is, and a picture only where.

Who may watch a block and who may type in it is in [authority](./authority.md).

## Headless processes

Gone in phux 2.0: a program runs in a terminal, as `phux spawn -- COMMAND` starts it.

## Watch events

[`phux watch --json`](./reference/cli.md#phux-watch) prints one object per line.
Dispatch on `event`. `terminal` names the block, as `@N`, or `HOST/@N` on another
computer, of whichever kind it is.

| `event` | Additional fields |
| --- | --- |
| `pane_spawned` | None |
| `pane_closed` | `exit_status` or null |
| `exited`, `killed` | `exit_code` or null. How the program ended, also while its pane stays |
| `title_changed`, `cwd_changed` | `title`, `cwd` |
| `idle`, `working`, `needs_you`, `done` | None. What an agent does |
| `asked` | `id`, `revision`, `question`, `suggestions[]` |
| `bell`, `command_started` | None |
| `command_finished` | `exit_code` or null |
| `notify` | `title`, `body` of a program's notification |
| Any other | An event that a creator declares, under its own name with its own JSON fields |

With `--all` come `session_created`, `session_renamed` and `session_deleted`,
each with `session` and `name`.

There is no cursor and no `seq`. After a gap `watch` reads again and prints the
difference. For a screen that holds still use `phux wait --idle`.

## What 1.x showed and 2.0 does not

A 2.0 server refuses these. Nothing takes the place of those without a word
after them.

| On 1.x | On 2.0 |
| --- | --- |
| `agent doc serve`: a document over a pipe | [`phux show`](#show-a-file-or-a-page), or [a creator](./creators.md) of your own |
| The ready-made tiles of a folder and of notifications | |
| `phux agent tree mirror`, `phux agent surface mirror`: a window or a whole screen | [`phux spawn --window screen`](./private-displays.md#your-own-screen) for a whole screen, on a Mac `--window PROGRAM:TITLE` for a window; `phux spawn --app NAME` for a program, and `phux agent tree` reads it |
| `[[mirrors]]` | The tile comes back by itself with its session |
| Picking a screen in an app | `phux spawn --window screen` |
| `[[producers]]` | `phux creator run` in a pane. It connects again by itself, but nothing starts it |
| `phux spawn --satellite HOST` | `phux spawn --target HOST/@N` opens one beside a block there |

## Where it is in the code

The server knows no kind. It keeps what is true of every block: its place, its
name, its runs, who may do what, and in which order it happened. A creator says
the rest in its declaration, terminals included. The contract is
[`phux-resource`](../crates/phux-resource/src/creator/mod.rs), and
`phux-creator-kit` checks any creator against it.

## From a script

`phux resource open` opens a tile of any creator and prints its number. `phux resource call` uses a method of it, as its buttons do:

```sh
phux resource open --session work CREATOR/FLAVOR --options '{"some": "setting"}'
phux resource methods @7
phux resource call @7 METHOD '{"an": "argument"}'
```

A dangerous method asks on a terminal, and elsewhere takes `--yes`. A call is made
once. `outcome_unknown` says that the answer did not come, and it may have been
done.

A script that started something with `--idempotency-key` and never heard what came
of it asks `phux resource made KEY`. It exits 1 when nothing was made.
