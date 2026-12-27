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
| A web page | `sh.phux.page` | `phux spawn --app chrome --browser URL` |
| A program with windows | `sh.phux.window` | `phux spawn --app NAME` ([Linux](./private-displays.md)) |
| Yours | The name you choose | [Write a creator](./creators.md) |

`phux ls --json` names the `creator` and `flavor` of each block.

## Publish your own kind

A creator is any program that writes and reads JSON lines:

```sh
phux creator run -- ./your-program
```

It says what its blocks show, what can be done with them, and which right each
of that takes. [Write a creator](./creators.md) has a whole example, and
[a tile that takes keys](./creator-tiles.md) is about pictures and input. What a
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

A phux 2.0 server does not run these yet.

## Watch events

[`phux watch --json`](./reference/cli.md#phux-watch) prints one object per line.
Dispatch on `event`. `terminal` names the block, as `@N`, of whichever kind it
is.

| `event` | Additional fields |
| --- | --- |
| `pane_spawned` | None |
| `pane_closed` | `exit_status` or null |
| `exited`, `killed` | `exit_code` or null. How the program ended, also while its pane stays |
| `title_changed`, `cwd_changed` | `title`, `cwd` |
| `idle`, `working`, `needs_you`, `done` | None. What an agent does |
| `asked` | `id`, `question`, `suggestions[]` |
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
| A document served over a pipe | [A creator](./creators.md) of your own |
| The ready-made tiles of a folder and of notifications | |
| `phux agent tree mirror`, `phux agent surface mirror`: a window or a whole screen | [`phux spawn --window screen`](./private-displays.md#your-own-screen) for a whole screen; `phux spawn --app NAME` for a program, and `phux agent tree` reads it |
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
