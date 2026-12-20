---
group: customize
order: 7
nav: Open a project
---

# Projects

Start outside phux in a checkout without `.phux/project.toml`. If the file
exists, skip `init` and [review its commands](#trust) before opening it.

```sh
phux project init
phux project status   # expect trusted
phux project open
```

## Writing a recipe

The starter opens your editor beside a shell and adds a second shell tab:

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

Each `[[tabs]]` entry is a tab. A tab's first pane needs no `split`; each
later one splits an earlier pane by `id`, `right` or `down`, with `ratio`
the share the target keeps. Recipes written as `[[windows]]` still open;
use one spelling per file.

| Key | Where | Means |
| --- | --- | --- |
| `name` | tab | Tab name |
| `id` | tab, pane | Name for `focus` and `split`: letters, digits, `-`, `_` |
| `command` | pane | Argv to run; omit for a shell |
| `exec` | pane | `true` closes the pane when `command` exits |
| `cwd` | tab, pane | Absolute or relative to the checkout; the pane overrides its tab |
| `env` | top, tab, pane | Variables; inner tables add to outer ones; no `PHUX_*` |
| `focus` | top | `"TAB.PANE"` to focus; default the first |

phux passes arguments literally. Use `sh -c` for expansion, as the editor
example does. By default a shell wrapper starts your shell when the command
exits. phux rejects unknown keys, missing split targets or directories,
and recipes with more than 64 panes before starting any pane.

## Opening

```sh
phux project open ~/code/site    # another checkout
phux project open site           # named project configured below
```

Reopening a running session skips the recipe. Edits take effect the next
time you create the session. `--json` prints the session and first pane
without attaching.

## Trust

`init` approves the starter. Review edits before approving them. Approval
covers those exact bytes across this repository's worktrees on this machine.

```sh
phux project trust
phux project status   # 0 trusted, 1 untrusted or absent, 2 unknown
```

`phux project untrust` revokes approval. Before running an unapproved recipe,
`open` shows it and asks. Without a terminal or with `--json`, it refuses.

## Named projects

Add this to [config.toml](./config.md). An explicit `recipe` path bypasses
approval, so use a file you control. Omit it to use the checkout's recipe.

```toml
[[projects]]
name = "site"
path = "~/code/site"                           # absolute or ~/; phux never scans
```

`phux project list` shows each project as `open`, `-`, `missing`, or `?`
(no server answered).

## Grouping sessions

The sidebar, session picker, and `phux ls` sort sessions by project. A
session created in a git checkout joins its repository's project group, across
machines. Link any other session by name; the server that owns it stores the
link:

```sh
phux project link notes phux    # put session "notes" in the phux group
phux project unlink notes
```

A link outranks the repository. `--remote me@mini` links a session on
another machine. `phux project inspect` maps a repository's worktrees to
their checkouts.
