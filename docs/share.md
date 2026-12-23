---
group: connect
order: 2.5
nav: Share files
---

# Shares

A share gives a folder a name that scripts and agents can use.

To copy files now, use [upload or download](./remote-reference.md#moving-files); the local store and [remote channel](#remote-access) differ.

```text
share root ── live files
    └─ .phux-share/trash/ ── removed files (restore)

journal, revisions and staged uploads: <state>/share/<name>.db
```

## Owner-socket store

Choose an unused host path; `create` reuses an existing directory and keeps its files.

```sh
phux share create notes --path ~/phux-shares/notes
```

Copy the output into `config.toml`. If `[share]` already exists, enable it
and append only `[[share.entries]]`.

**Fully linked machines get read-write access by default.** To keep the
folder private, add `joined = "none"` to the new entry before saving.
Check the config, then write and read back a file:

```sh
phux config check && phux config reload
phux share ls notes
printf 'ready\n' | phux share write notes status.txt --if-absent
phux share read notes status.txt
```

The last command prints `ready`. If `status.txt` exists, use a different
filename for both commands. The share root cannot be your home directory,
one of its ancestors, a system directory or a path inside `.git`.

## Remote access

The hub checks [share grants](./security.md#share-grants) on every request.
`forbidden` means the grant excludes the path or operation.
`not_yet_available` means the remote operation is unavailable even with
a valid grant. Don't broaden permissions to fix it. Remote `pull` and
`push` cannot transfer files yet.

- `[share] enabled = false` disables the channel and hides all folders.
- `excludes` applies on the next command or scan.
- Each `[[share.entries]]` needs `name` and `path`. Use `joined` or `exclude`
  to restrict satellites with `link = "full"`. A share key grants no other access.

Old `[[share]]` entries become `[[share.entries]]` with a `path` each; `phux config check` warns about empty paths.

## Paths

Paths are relative to the share folder. `a//b`, `a/./b`, trailing `/`, `..`, leading `/`, NUL, and control characters are refused; `src/.` returns `invalid_path`. The store reserves `.phux-share` and `.phux-tmp-*` names after folding ASCII case and dropping HFS+ ignored characters, so `.PHUX-SHARE` is reserved too.

Grants compare one component at a time as exact bytes, not prefixes or case-folded: `a` covers `a/b`, not `A/b` or `ab/x`. `mv` checks both source and destination.

Each component is opened from `/` without following symlinks under a held directory descriptor, so a swapped symlink cannot redirect reads or writes.

## Read and write

| Command | Effect |
| --- | --- |
| `phux share ls notes` | List the root. Add `--prefix dir` for a subdirectory. |
| `phux share read notes note` | Print bytes only after verifying revision, size and hash. |
| `phux share write notes note` | Read stdin or `--from FILE`. Use `--if-absent` to prevent overwriting. |
| `phux share edit notes note --old OLD --new NEW` | Replace text only if it occurs exactly once. |
| `phux share mv notes from to` | Move a file. Both paths must be allowed. |
| `phux share rm notes note` | Move a file to trash. Directories are refused. |
| `phux share restore notes note` | Restore the newest copy before `trash-ttl-secs` expires. |

The quota includes live files, staged uploads and trash. A rate violation
returns `too_large` with the limit. Stale uploads expire.

Writes sync a temporary file, rename it and sync the directory. A crash
before the rename leaves the original intact. Writes never replace hard-linked
files, symlinks or FIFOs.

Requests carry a bounded amount of file data; the CLI chunks larger files. The file limit is fixed; `max-file-bytes` can lower it. Multipart writes reuse `upload_id`, set `offset` to bytes already sent, and `end: true` on the last chunk; single-request writes at offset zero need no upload ID.

## Revisions

Use the revision to guard writes and the sequence for the [change feed](#change-feed); a new path gets revision 1, and change record and sequence advance in one transaction.

```text
read (rev N) ──▶ write/edit/rm --base-rev N ──▶ accepted: rev N+1
                                             └─▶ stale_revision (current_rev)
```

An untracked path has revision 0 even if a file exists; a tracked path can keep its revision after disappearing. Use `--if-absent` when creating files. After an outside edit, a read may return new bytes with the old revision; a write with `--base-rev` checks contents and rejects stale bytes.

`--base-rev N` publishes, edits, or removes only at revision `N`. On mismatch, `--json` reports `stale_revision` with `current_rev` and `current_sha`, leaving the file unchanged; read again before retrying. `mv --from-rev` checks the source; `--to-rev` checks an existing destination.

If a reply is lost, retry `phux share write` with the original `--idempotency-key`; the server returns the recorded answer for the same caller, share, and path, even with a new upload ID. Use a fresh key per write.

## Grep

`phux share grep notes PATTERN` searches from the share top. `--prefix` starts at that directory or file; `--fixed` matches literal text; `--context N` keeps N surrounding lines. Results are capped; `truncated` reports a cap stopped the walk. The walk skips `.git` (including case-folded spellings), `node_modules`, `target`, `.venv`, `.env`, and files over the file limit unless `--all`. Each directory is read through its parent's descriptor without following symlinks.

## Change feed

`phux share changes notes --after 0 --wait 60` returns rows after `--after`, answering as soon as one exists or with an empty list when `--wait` elapses. `--wait` and `--limit` are capped; `--limit` defaults to 100. With `--json`, check `op` on stdout: `changes` has the next `cursor`; `cursor_expired` has `oldest` and exits 1. Pass `cursor` as `--after` even on an empty page; it moves past withheld rows.

A row has `seq`, `path`, `op`, `rev`, `sha256`, `size`, `actor_credential`, and `ts` (Unix ms). Publishing emits `create` for a new path or `write` for a tracked path (including edits); removal emits `rm`; the scanner reports `external`. A move emits one `mv` row with the destination and omits the old name, so refresh cached listings after moves.

`actor_credential` is the caller's credential ID; it is empty for the local-socket owner and scanner rows. A share grant sees only paths it covers; other callers' credential IDs are blank.

The journal history is bounded. Missed rows or a cursor ahead yield `cursor_expired`: list the share again, then pass the error's `oldest` as `--after`. That skips the first retained row, already covered by the refresh; to replay it too, use `oldest - 1` only when rows remain. An empty journal's `oldest` is the current sequence, possibly zero.

The server scans configured shares periodically. The first complete scan records untracked files without feeding them; later scans report new files, changed contents, and removals. Scans skip symlinks, `.git`, and `.phux-share`. The feed drops non-relative paths; only the local-socket owner sees all paths and credential IDs, and credentials without `SHARE` get no rows. Dropping the connection abandons a wait without removing rows.

## MCP

`phux mcp` serves `phux_share_ls`, `phux_share_read`, `phux_share_write`, `phux_share_rm`, `phux_share_edit`, `phux_share_grep`, and `phux_share_changes`; they use the same client as `phux share`. While `[share] enabled` is false, each returns `share disabled`.

For MCP, `if_absent: true` creates a file; `base_rev` returns `stale_revision` and `current_rev` on mismatch; `old` must occur once, and empty `new` deletes it.

On the owner socket, `phux_share_changes` returns one page; each change has `path`, `op`, and `rev`. Pass `seq` as `since_seq` next time, even when empty (the first call defaults to zero). On `cursor_expired`, list the share again and follow the error's retry instruction. With `PHUX_SHARE_KEY`, the feed stays unavailable until the server can enforce the grant on that connection.

`phux_share_grep` searches a regex `pattern` across the share or under `path`, returning each match's share-relative path, one-based line number, and text. Check `truncated` before treating results as complete.

**`PHUX_SHARE_KEY` limits the tools an agent sees. It does not restrict which files the agent can access through those tools.** Requests use the owner's local socket without checking a share credential. The process rejects a caller-supplied `socket` and refuses empty, blank, or invalid UTF-8 values. See [hand off through a share](./agent-reference.md#hand-off-through-a-share).

## Errors

**`stale_revision`.** The file changed since `base_rev`. Re-read, reconcile, and retry with the new revision.

**`forbidden`.** The path is excluded (`.git`, `.env`, `node_modules`, `.venv`, `target`, configured `excludes`, including case-folded spellings), `--if-absent` hit an existing name, the file is a symlink, fifo, or has multiple names, or restore targets an existing path.

**`cursor_expired`.** Your cursor fell outside the retained journal. List the share again, then [resume the change feed](#change-feed) with `--after` set to `oldest`.

**`not_yet_available`.** Remote `pull` and `push` cannot transfer files yet; use [upload or download](./remote-reference.md#moving-files) given host access.

**`too_large`.** A size or write rate exceeded its cap; the message names the limit. Raise the matching `[share]` key or write less. The file ceiling is fixed. Removing past the bulk-delete rail waits for `phux share confirm ID`.

## Older builds

Before downgrading, ensure the older version understands `[share]` and any new uplink or registry fields; unknown fields make it reject the whole file, blocking startup or all registry credentials.
