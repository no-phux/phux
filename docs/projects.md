---
group: customize
order: 7
nav: Open a project
---

# Projects

A project recipe starts a session with the commands and layout you use for a checkout.

Start outside phux. If `.phux/project.toml` exists,
skip `init` and [review its commands](#trust) before opening it.

```sh
phux project init
phux project status   # expect trusted
phux project open
```

## Writing a recipe

The starter opens an editor beside a shell, and a second shell tab:

```toml
[[tabs]]
name = "code"
panes = [
  { id = "editor", command = ["sh", "-c", "exec ${EDITOR:-vi} ."] },
  { split = { target = "editor", direction = "right", ratio = 0.6 } },
]

[[tabs]]
name = "shell"
```

Each `[[tabs]]` entry is a tab. Its first pane needs no `split`; later panes
split an earlier `target` in direction `right` or `down`, with `ratio` the
target's share (0 < ratio < 1, default 0.5). Older recipes say `[[windows]]`;
pick one spelling.

| Key | Where | Means |
| --- | --- | --- |
| `name` | tab | Tab name |
| `id` | tab, pane | Name for `focus`/`split.target`: letters, digits, `-`, `_` |
| `command` | pane | Argv; omit for a shell |
| `exec` | pane | Close when `command` exits |
| `integration` | pane | Named launch integration instead of `command`; not with `command`/`exec` |
| `block` | pane | A block of another kind, by the name of its creator: `FLAVOR` or `CREATOR/FLAVOR`. Not with anything to run |
| `options` | pane | What the creator of a `block` is told; its own defaults without |
| `split` | pane | `{ target, direction, ratio? }` beside an earlier pane |
| `cwd` | tab, pane | Absolute or checkout-relative; pane overrides tab |
| `env` | top, tab, pane | Variables; inner add to outer; no `PHUX_*` |
| `panes` | tab | Panes in order; empty/omitted means one shell |
| `focus` | top | `"TAB.PANE"`; checked, but phux 2.0 begins in the first pane |

A pane is a terminal unless it says `block`: with a creator that shows web pages,
`{ block = "page", options = { url = "http://localhost:3000" } }` puts the site
beside its server.

Arguments pass literally; use `sh -c` for expansion. A non-`exec` command
exits into your shell. Unknown keys, bad ids, targets, ratios or directories,
and more than 64 panes are rejected before starting.

## Opening

```sh
phux project open ~/code/site    # another checkout
phux project open site           # named project configured below
```

Reopening a running session skips the recipe; edits apply to the next new
session. `--json` prints the session and first pane without attaching.

A session stays when its last pane closes, and `open` then shows it empty. To
have the recipe's panes again, end it with `phux kill NAME` and open the project.

## Trust

`init` approves the starter; review edits before approving them. Approval
covers those exact bytes across this repository's worktrees on this machine.

```sh
phux project trust
phux project status   # 0 trusted, 1 untrusted or absent, 2 unknown
```

`phux project untrust` revokes approval. For an unapproved recipe, `open`
shows it and asks; without a terminal or with `--json` it refuses. It says when
an approved one has changed, and shows control and direction characters as
`\u{9b}`.

Approval covers the recipe, not the scripts it calls: those may do something
else after a pull. An agent in your pane can type `phux project trust` as you can.

## Named projects

Add this to [config.toml](./config.md). An explicit `recipe` path bypasses
approval, so use a file you control; omit it for the checkout's recipe.

```toml
[[projects]]
name = "site"
path = "~/code/site"                           # absolute or ~/; phux never scans
```

`phux project list` shows each project as `open`, `-`, `missing`, or `?`
(no server answered).

## Grouping sessions

The sidebar, session picker, and `phux ls` sort sessions by project. A git
checkout's session joins its repository's project group across machines;
link another session by name; its owning server stores the link:

```sh
phux project link notes phux    # put session "notes" in the phux group
phux project unlink notes
```

A link outranks the repository; `--remote me@mini` links on another machine.
`phux worktree list` maps a repository's worktrees to their checkouts.

## From phux 1.x

Recipes, trust and `[[projects]]` stay as they were. Three things are other:

- `project open --prefer-native` is gone. A pane may be [any block](#writing-a-recipe).
- `project inspect` is gone: `phux worktree list --json`.
- `focus` in a recipe is still checked, but the first pane is in front.
