---
group: connect
order: 2.5
nav: Share files
---

# Shares

A share gives a folder a name that scripts and agents can use. To copy a
file between machines now, use [upload or download](./remote.md#moving-files).
The local store and the [remote channel](#remote-access) support different
operations.

## Owner-socket store

Choose an unused path on the host. `create` reuses an existing directory
and leaves its files in place.

```sh
phux share create notes --path ~/phux-shares/notes
```

Copy the output into `config.toml`. If `[share]` exists, check that it’s
enabled and append only the `[[share.entries]]` block. Fully joined
machines get read-write access by default. To prevent that, add
`joined = "none"` to the new entry before saving.
Check the config, then write and read back a new file:

```sh
phux config check && phux config reload
phux share ls notes
printf 'ready\n' | phux share write notes status.txt --if-absent
phux share read notes status.txt
```

The last command should print `ready`. If you see `the write was refused`,
check `phux share ls notes` first. If `status.txt` exists, choose a new
name for both commands. A share root cannot be your home directory, an ancestor
of it, a system directory or a directory inside `.git`.

## Remote access

The hub checks [share grants](./security.md#share-grants) on each request.
Remote `read`, `write`, `edit`, `grep` and `changes` can return
`not_yet_available` even with a valid grant. Broadening the grant won't
help. A path or operation outside the grant returns `forbidden`.
Remote `pull` and `push` cannot transfer files in this build.

A `[share]` table lists the folders. `enabled` defaults to on;
`enabled = false` refuses the share channel and lists nothing. `excludes`
is re-read from that file on each share command and each scan tick, so an
edit applies without a restart. Each
`[[share.entries]]` folder needs a `name` and a `path`, and is read-write
for every machine whose satellite entry says `link = "full"`, unless
`joined` or `exclude` says otherwise. That is not owner access. A share
key implies nothing else.

To migrate `[[share]]` entries from v0.174.0, use `[[share.entries]]`
and supply a `path` for each folder. `phux config check` warns about
empty paths. Upgrade desktop app versions 0.1.71–0.1.74 before editing settings with a
`[share]` table.

## Paths

A path in a command is relative to that share's folder. `a//b`, `a/./b`,
a trailing `/`, `..`, a leading `/`, NUL, and other control characters are
refused. `src/.` returns `invalid_path`. The store reserves `.phux-share`
and names starting with `.phux-tmp-`. It checks them after folding ASCII
case and dropping characters HFS+ ignores, so `.PHUX-SHARE` is reserved too.

A grant is compared one component at a time, as exact bytes, not as a
string prefix and not after case folding. A grant on `a` covers `a/b` and
does not cover `A/b` or `ab/x`. Case folding is only for the refusals
above. `mv` checks the source and the destination the same way.

The server opens the folder from `/` with `openat(O_NOFOLLOW)` on each
component, and holds that directory descriptor. A symlink swapped in for a
component does not redirect the read or the write.

## Read and write

`phux share ls notes` lists the top of the share. Until a scan finishes,
it warns that the share is not baselined. `phux share ls notes
--prefix dir` lists that directory. `phux share read notes note` writes
the bytes to stdout, repeating the read from the next offset until the
file's size is covered. Revision, size, and hash are taken from the first
chunk. A later chunk that disagrees, a short or empty chunk before that
size, or a byte count that does not match it, is an error and writes
nothing. `phux share write notes note` reads stdin, and
`--from FILE` reads a file. `--if-absent` refuses when the name already
exists. `phux share edit notes note --old OLD --new NEW` replaces the one
occurrence of `OLD`. Zero occurrences, or more than one, are refused and
the file is left as it was. `phux share mv notes from to` moves a file.
`phux share rm notes note` removes a file, not a directory.
`phux share restore notes note` puts back the newest copy still in
`.phux-share/trash`. A removed file stays there for `trash-ttl-secs`
(one hour when the key is omitted). `phux share grep notes PATTERN`
searches file text. A write past `write-rate-bytes` in one
`write-rate-window-secs` is `too_large` and names that limit. A staged
upload older than an hour is dropped, and one caller can have at most
eight live stages. The share quota counts live files, those stages, and
trash once each.

A write creates a temporary file in the destination's parent directory,
fsyncs the file, and `renameat`s it onto the name in that same directory.
The directory is fsynced after the rename. A crash before the rename
leaves the old bytes in place. The temporary file is not in one shared
directory, so the rename does not cross devices.

`--if-absent` publishes with `renameat2(RENAME_NOREPLACE)` on Linux and
`renameatx_np(RENAME_EXCL)` on macOS. On any other Unix there is no
exclusive rename; the share's lock is what keeps two writers apart. A file
with more than one name (`nlink > 1`), a symlink, or a fifo is not
replaced.

Each request carries up to 64 KiB of file data. The CLI splits larger
files into chunks. The file limit is 8 MiB; `max-file-bytes` can lower it.

For a multipart write, keep the same `upload_id` and set `offset` to the
number of bytes already sent. The server appends each chunk to a temporary
file for that caller, share, path and upload ID. Set `end: false` until
the last chunk, then `end: true` to publish. A single request at offset
zero with `end: true` needs no upload ID.

## Revisions

Use the file's revision to guard a write and the share's sequence number
to follow the [change feed](#change-feed). Publishing a new path gives it
revision 1. The server records the file change and advances the sequence
in one transaction in `<state>/share/<name>.db`.

An untracked path has revision 0 even if a file exists there. A tracked
path can keep its revision after the file disappears. Use `--if-absent`
when creating a file to avoid overwriting one.

After an outside edit, a read can return the new bytes with the old
revision. A write with `--base-rev` checks the contents and rejects the
old revision if the bytes changed.

`--base-rev N` publishes, edits, or removes only when the file's revision
is `N`. On a mismatch, `--json` reports `stale_revision` with `current_rev`
and `current_sha`. The file stays unchanged. Read it again before
retrying. For `mv`, use `--from-rev` to check the source. To replace an
existing destination, supply its current revision with `--to-rev`.

If you lose a reply, retry `phux share write` with the original
`--idempotency-key`. For the same caller, share and path, the server
returns the recorded answer even if the retry uses a new upload ID.
Use a fresh key for each new write.

## Grep

`phux share grep notes PATTERN` searches from the top of the share.
`--prefix` starts at that directory, or at that file. `--fixed` matches
the pattern as text. `--context N` keeps N lines before and after a
matching line. The answer holds at most 10,000 matching lines and 1 MiB
of path and line text. `truncated` is true when a cap stops the walk.
Names `.git` (every spelling the path check uses), `node_modules`,
`target`, `.venv`, and `.env` are skipped. A file larger than 8 MiB is
skipped unless `--all`. The walk reads each directory through the
descriptor of its parent and does not follow a symlink.

## Change feed

`phux share changes notes --after 0 --wait 60` returns journal rows whose
sequence is greater than `--after`. It answers as soon as one exists, or
with an empty list when `--wait` elapses. `--wait` is at most 60 seconds.
`--limit` is at most 1000 rows; the default is 100. With `--json`, check
`op` on stdout: `changes` includes the next `cursor`, `cursor_expired`
includes `oldest` and exits 1. Pass `cursor` as `--after` even on an
empty page. It moves past rows the feed withheld.

A row is `seq`, `path`, `op`, `rev`, `sha256`, `size`, `actor_credential`,
and `ts`. `ts` is Unix time in milliseconds. A publish emits `create`
for a new path or `write` for a tracked path, including an edit. A removal
emits `rm`. The background scanner reports changes as `external`.

A move emits one `mv` row with the destination path. The row omits the
old name. If you cache paths, refresh the listing after a move.

`actor_credential` is the caller's credential id. It is empty for the
owner on the local socket, and empty for a row the scanner appended. A
credential with a share grant sees only paths that grant covers. A read
grant and a read-write grant both see those rows. A grant on another
folder, or on a prefix that does not cover the path, sees nothing, and
another caller's credential id is blank.

The journal keeps up to 100,000 rows for up to 7 days. If you missed
rows or your cursor is ahead of the share, you get `cursor_expired`.
List the share again to refresh your view, then pass the error's `oldest`
as `--after`. This skips the first retained row, already covered by the
refresh. To replay that row too, use `oldest - 1` only when rows remain.
In an empty journal, `oldest` is the current sequence, possibly zero.

The server scans configured shares every 30 seconds. The first complete
scan records untracked files without adding them to the feed. Later scans
report new files, changed contents and removals. A scan can commit in
several batches. The scanner skips symlinks, `.git` and `.phux-share`.

The feed drops paths that aren't relative to the share. Only the owner on
the local socket sees every path and credential ID. A credential that
cannot call `SHARE` gets no rows.

Dropping the connection abandons a wait. The wait does not remove rows.

## MCP

`phux mcp` serves `phux_share_ls`, `phux_share_read`, `phux_share_write`,
`phux_share_rm`, `phux_share_edit`, `phux_share_grep`, and
`phux_share_changes`. They call the same client as `phux share`. While
`[share] enabled` is false, each tool returns `share disabled`.

`phux_share_write` with `if_absent` true creates a file. A `base_rev` on
write or edit tells the server which revision you read. If it has changed,
the server returns `stale_revision` and `current_rev` without changing the
file. For an edit, `old` must occur exactly once. Set `new` to an empty
string to delete that occurrence.

On the owner socket, `phux_share_changes` returns one page immediately.
Each change contains `path`, `op`, and `rev`. Pass the page's `seq` as
`since_seq` on the next call, even if `changes` is empty. The first call
defaults to zero. On `cursor_expired`, list the share again and follow the
retry instruction in the error. The feed stays unavailable with
`PHUX_SHARE_KEY` until the server can enforce the grant on that connection.

`phux_share_grep` searches for a regex `pattern` in the whole share or
within a file or directory named by `path`. Each match includes the
share-relative path, one-based line number, and matching text. Check
`truncated` before treating the results as complete.

**`PHUX_SHARE_KEY` limits the tools an agent sees. It does not restrict
which files the agent can access through those tools.** Requests still use
the owner's local socket without checking a share credential. The process
rejects a caller-supplied `socket` and refuses to start if the variable is
empty, blank or invalid UTF-8. See [hand off through a share](./agents.md#hand-off-through-a-share).

## Older builds

Before downgrading, check that the older version understands `[share]`
and any new uplink or registry fields. An unknown field causes it to
reject the entire file. That can prevent startup or make every credential
in a registry unavailable.
