---
group: build
order: 6
---

# Shares

A share is a folder on the server, plus a revision database next to the
server's other state. `phux share` reads, writes, edits, moves, and
searches files in that folder. `[share] enabled` defaults to true, so the
server advertises `SHARE`. `enabled = false` clears that advertisement
and a `SHARE` command is `UNAVAILABLE`. With no `[[share.entries]]` the
server lists nothing, every path is not found, and it does not create a
store directory or a database.

```toml
[share]
enabled = true

[[share.entries]]
name = "notes"
path = "~/phux-shares/notes"
```

`name` is what commands use. It is letters, digits, `_`, and `-`, at most
64 characters, and it starts with a letter or a digit. `path` is the
folder. A leading `~` or `$HOME` is your home directory. The path is
checked after it is canonicalized, so a symlink or `..` does not get
around the refusal. Refused: `/`, your home directory and its parents
(`/home`, `/Users`), system directories (`/etc`, `/usr`, `/bin`, `/sbin`,
`/var`, `/System`, `/Library`, `/private`, `/proc`, `/sys`, `/dev`,
`/boot`, and the Windows directories `Windows`, `Program Files`, and
`ProgramData`), and any path with a `.git` component (`.GIT`, `git~1`,
and the spellings HFS+ treats as `.git` count).

`phux share create notes --path ~/phux-shares/notes` creates the directory
and prints those lines, plus who can use the share. It does not edit
`config.toml`. Add the lines and start the server again. While `enabled`
is false, `ls`, `read`, `write`, `edit`, `mv`, `rm`, and `grep` do not run.

`SHARE` stays on the server's existing endpoint. There is no new port and
no new bind.

## Access

adding a [[share]] makes it read-write for all joined machines.

The owner and the local socket can use a share. A hub also names the
machines in `[[satellites]]`. `phux share ls` and `phux share create`
print that list: `owner`, `local`, then each enabled satellite. They only
read the satellite registry. Mapping a full join onto the `SHARE` command
is a later change; until then the wire command is still the owner socket.

## Threat model

A machine that has fully joined the hub is trusted with every share. If
that machine is compromised, it can write the shares, including replacing
and removing files, the same as the owner can from the local socket.
Shares are not a boundary between joined machines. A share root that is
the home directory, a parent of home, or a system directory is refused so
a share cannot be pointed at those trees.

## Paths

A path in a command is relative to that share's folder. `a//b`, `a/./b`,
a trailing `/`, `..`, a leading `/`, NUL, and other control characters are
refused. So are the names the store uses itself, after ASCII case folding
and the characters HFS+ ignores: `.phux-share` and anything starting with
`.phux-tmp-`. `.PHUX-SHARE` is the same name on APFS.

A grant is compared one component at a time, as exact bytes, not as a
string prefix and not after case folding. A grant on `a` covers `a/b` and
does not cover `A/b` or `ab/x`. Case folding is only for the refusals
above. `mv` checks the source and the destination the same way.

The server opens the folder from `/` with `openat(O_NOFOLLOW)` on each
component, and holds that directory descriptor. A symlink swapped in for a
component does not redirect the read or the write.

## Read and write

`phux share ls notes` lists the top of the share. `phux share ls notes
--prefix dir` lists that directory. `phux share read notes note` writes
the bytes to stdout. `phux share write notes note` reads stdin, and
`--from FILE` reads a file. `--if-absent` refuses when the name already
exists. `phux share edit notes note --old OLD --new NEW` replaces the one
occurrence of `OLD`. Zero occurrences, or more than one, are refused and
the file is left as it was. `phux share mv notes from to` moves a file.
`phux share rm notes note` removes a file, not a directory.
`phux share grep notes PATTERN` searches file text.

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

One request carries at most 64 KiB. A file is at most 8 MiB. A write with
`end: false` stages bytes and does not publish them. The next write
continues at `offset`. `end` defaults to true.

A write streams each chunk into a temporary file in the destination's
parent directory and hashes the bytes as they arrive. Each chunk is
written at the end of that file. The bytes already there are not read
back or copied. The server keeps that temporary file only until the write
ends or the process stops. It does not stage the bytes in SQLite.

## Revisions

Each published file has a revision, starting at 1. A missing file is
revision 0. The share has one sequence number in
`<state>/share/<name>.db`. The sequence bump and the file-row change
commit in one transaction, on each publish, edit, removal, move, and
external change. The server holds one directory descriptor and one
database connection per share; a command does not open the folder again.

The tables are `files` (path, revision, sha256, size, mtime, mtime
nanoseconds, inode, and `write` or `external`), `meta` (the sequence),
and `idem` (credential, share, key, request hash, answer).

`--base-rev N` publishes, edits, or removes only when the file's revision
is `N`. `--if-absent` publishes only when the file is absent. A mismatch
answers `stale_revision` with `current_rev` and `current_sha`, and the
file is unchanged. `mv` checks the source when `--from-rev` is set. The
destination must be absent unless `--to-rev` is its current revision. A
mismatch leaves both paths unchanged.

`--idempotency-key` is stored with the caller's credential and the share
name, bound to a hash of the request. `phux share write` sends the key on
the publishing request. The same key and the same request return the first
answer and do not publish a second revision. The same key with a different
request is refused.

On access the server compares the file's size, modification time, and
inode with the stored row. When any of them differ, it hashes the file
again and increases the revision. That revision is an external change, so
a later `--base-rev` sees it.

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

## Older builds

`Config`, `UplinkConfigEntry`, and the workload registry's `RegistryRecord`
refuse unknown fields. An older phux that reads a `config.toml` containing
`[share]`, or an uplink entry or registry record with a field it does not
know, rejects the whole file. It does not load the uplink client key or
any registry credential from that file. Share state stays in its own table
and its own database so a share write does not add a field to those
records. Adding `[share]` to a config file still means an older binary
will not start from that file until the lines are removed.
