---
group: connect
order: 2.5
nav: Share files
---

# Shares

A share is a folder, or one file, that people and agents work in together. It is
a block like a terminal: it can be a tile, it has a name and a number, and whoever
may see it may read the files. Whoever may type into it may write them.

```sh
phux share create ~/notes
printf 'ready\n' | phux share write notes status.txt
phux share read notes status.txt
```

`create` makes the folder when it is not there. It is called what the folder is
called, or `--name NAME`. To copy one file now, use
[upload or download](./remote-reference.md#moving-files).

New shares go to a session `shares`, so nobody gets one with a session they may
already see. `--here` shows it beside your block instead. `phux kill notes` ends the
share and every link to it; the folder on disk stays as it is.

## Commands

| Command | What it does |
| --- | --- |
| `phux share ls notes [DIR]` | List a folder |
| `phux share read notes plan.md` | Print a file; `--line 10 --max-lines 20` or `--offset`, `--max-bytes` print a part |
| `phux share write notes plan.md` | Write stdin, `--from FILE` or `--text TEXT`; `--if-absent` never replaces one |
| `phux share edit notes plan.md --old A --new B` | Replace text that is there once |
| `phux share mv notes a.md b.md` | Move a file to a free name |
| `phux share rm notes plan.md` | Put a file in the trash |
| `phux share restore notes plan.md` | Put it back |
| `phux share grep notes PATTERN [PATH]` | Search the files |
| `phux share changes notes --after N --wait 60s` | Say what changed, also by other programs |
| `phux share link notes --ttl 1h` | Print a [link for a browser](#give-it-to-others) |

A share of [another computer](./remote.md) is `COMPUTER/notes`. When it is not linked,
a change needs the number of the share there: `COMPUTER/@7`. All of them take `--json`,
and the MCP tools `phux_share_*` do the same.

Every answer in JSON has `schema_version` 1, and:

| Command | Fields |
| --- | --- |
| `create` | as [`phux new`](./cli-results.md) |
| `ls` | `path`, `entries` (`name`, `kind`: `file`, `folder` or `link`, `size`), `more` |
| `read` | `path`, `version`, `size` (of the whole file), `text` or `data_base64`, `offset` or `line`, `truncated`, `next_offset` or `next_line` |
| `write`, `edit`, `mv`, `restore` | `path`, `version`, `size` |
| `rm` | `path` |
| `grep` | `hits` (`path`, `line`, `text`), `more` |
| `changes` | `changes` (`number`, `path`, `what`: `created`, `written` or `removed`, `now`, `by`, `at`), `next`, `missed` |
| `link` | `link`, `credential_id`, `name`, `expires_at` |

## Two who write at once

`read --json` and every change say the `version` of the file. Give it back with
`--base VERSION`, and nothing is done if somebody else changed the file since:
the refusal has `cause_code` `version_differs` and says the present version. Read
the file again, and go on from there. `edit` needs no `--base`: its text has to be
there once.

A file is replaced as a whole. Whoever reads it sees the old one or the new one,
also when the computer goes down meanwhile.

## What is shared

- Paths are those in the folder. No path leads out of it: `..`, a leading `/` and
  symbolic links are refused.
- `.git`, `.env`, `node_modules`, `.venv` and `target` are left out, wherever they
  are and however they are spelled. `--leave-out NAME` adds more.
- A file with a second name (a hard link) is neither read nor written, for the
  other name may be outside the folder. `cp` makes a file of its own.
- An edit keeps the mode of the file.
- A file has at most 8 MiB, and a share 10 GiB. A guest writes at most 32 MiB in
  10 seconds.

## The trash

Removed files are in `.phux-share/trash` of the shared folder, for 7 days, at most
1 GiB and 10,000 files. When it is full a removal is refused, and nothing is
deleted for good: empty the folder yourself. Git ignores it, and `ls`, `grep` and
links never show it.

## Give it to others

- **To look at, in a browser:** `phux share link notes --ttl 1h`. Whoever has the
  link sees that share and nothing else, and can't write. It ends by itself, with
  the share, or with `phux pair revoke ID`. The browser opens it at
  link.phux.computer and connects from there straight to your computer. For that it
  needs an address with a certificate that it trusts, and the one that phux makes for
  itself is none: [how to get one](./remote-reference.md#a-certificate-that-browsers-trust).
  See also [what a link opens](./security.md#share-links).
- **To somebody else, to work in it:** `phux pair --only notes --may type --as Ana`.
  They read and write in that share, and have [nothing else](./remote-reference.md#inviting-somebody-to-one-block).
- **To an agent here:** give it the name.
- **To other computers of yours:** [link them](./remote.md). They see it as they
  see your sessions.

An administrator can [forbid shares](./machine-policy.md).

## Follow changes

`changes` says what was created, written and removed after a number, and by whom
when it was done through phux. Give `next` of the answer as `--after` the next time.
The last 1000 are kept: `missed` means that there were more, so read the files again.
What other programs do is seen within some seconds.

## In a program

The block is made by `phux.share` with the flavor `folder` and these options:

```json
{"folder": "/home/ana/notes", "only": null, "leave_out": null}
```

It has the methods `share.list`, `share.read`, `share.grep` and `share.changes` for
whoever may observe it, and `share.write`, `share.edit`, `share.move`,
`share.remove` and `share.restore` for whoever may type into it. Its output `page`
shows the file of a share of one file, or a list of the folder. The event
`share.changed` says that there is something new. Fields:
[`words.rs`](../crates/phux-share/src/words.rs).

## From phux 1.x

The entries under `[share]` in `config.toml` are not served any more. `phux config
check` prints the `phux share create` line for each. Files, and what was in the
trash, stay where they are.
