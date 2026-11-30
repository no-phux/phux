---
group: build
order: 6
---

# Shares

A share is a folder on the server, plus a revision database next to the
server's other state. `phux share` reads and writes files in that folder.
`[share] enabled` defaults to true, so the server advertises `SHARE`.
`enabled = false` clears that advertisement and a `SHARE` command is
`UNAVAILABLE`. With no `[[share.entries]]` the server lists nothing, every
path is not found, and it does not create a store directory or a database.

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
(`/home`, `/Users`, any ASCII case), system directories (`/etc`, `/usr`,
`/bin`, `/sbin`, `/var`, `/System`, `/Library`, `/private`, `/proc`,
`/sys`, `/dev`, `/boot`, and the Windows directories `Windows`,
`Program Files`, and `ProgramData`), and any path with a `.git` component
(`.GIT`, `git~1`, and the spellings HFS+ treats as `.git` count).
`/home/example/shares/notes` is allowed. A path that does not exist yet is
resolved from the longest prefix that does, so a symlink in that prefix
is not what the server opens.

`phux share create notes --path ~/phux-shares/notes` creates the directory
and prints those lines, plus who can use the share. It does not edit
`config.toml`. Add the lines and start the server again. While `enabled`
is false, `ls`, `read`, `write`, and `rm` do not run.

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

The same fold refuses writes and remote reads of `.git`, `.env`,
`node_modules`, `.venv`, and `target`, and of a path with one of those as
a component. `phux share ls` still lists them. `.ENV`, `NODE_MODULES`,
`.Venv.`, `Target`, and the HFS+ spellings are the same names. Set
`excludes` to replace the list; `excludes = []` turns it off. A removal
of an excluded name is refused too.

A grant is compared one component at a time, as exact bytes, not as a
string prefix and not after case folding. A grant on `a` covers `a/b` and
does not cover `A/b` or `ab/x`. Case folding is only for the refusals
above. A move, when one is added, has to pass that check for both the
source and the destination.

The server opens the folder from `/` with `openat(O_NOFOLLOW)` on each
component, and holds that directory descriptor. A symlink swapped in for a
component does not redirect the read or the write.

## Read and write

`phux share ls notes` lists the top of the share. `phux share ls notes
--prefix dir` lists that directory. `phux share read notes note` writes
the bytes to stdout. `phux share write notes note` reads stdin, and
`--from FILE` reads a file. `--if-absent` refuses when the name already
exists. `phux share rm notes note` moves a file into
`.phux-share/trash/<seq>-<name>`. It does not remove a directory. The
trash is kept for `trash-ttl-secs` (one hour when the key is omitted).
`phux share restore notes note` puts the newest entry for that path back,
and refuses when the path already exists. `phux share confirm ID` releases
one held removal. The id is a held-action approval (`phux approvals`);
confirm is that approval, not a second mechanism.

A write creates a temporary file in the destination's parent directory,
fsyncs the file, and `renameat`s it onto the name in that same directory.
The directory is fsynced after the rename. If that directory fsync fails,
the write still succeeds: the name is already published. A failure of the
file fsync, before the rename, fails the write and leaves the old bytes.
A crash before the rename leaves the old bytes in place. The temporary
file is not in one shared directory, so the rename does not cross
devices. Opening the share, and the start of a write, deletes
`.phux-tmp-*` files whose process is gone, including the case-folded and
HFS+ spellings. A temporary this process is still writing is left alone.
Replacing a file keeps its permission bits. A new file is created `0600`.

`--if-absent` publishes with `renameat2(RENAME_NOREPLACE)` on Linux and
`renameatx_np(RENAME_EXCL)` on macOS. On any other Unix there is no
exclusive rename; the share's lock is what keeps two writers apart. A file
with more than one name (`nlink > 1`), a symlink, or a fifo is not
replaced.

One request carries at most 64 KiB. A file is at most `max-file-bytes`
(1 GiB when omitted, and never more than that protocol ceiling). A share,
live files plus trash, is at most `max-share-bytes` (10 GiB). One
credential may write `write-rate-bytes` (32 MiB) per
`write-rate-window-secs` (10). Going past any of those is `too_large`,
and the error names the limit. A write with `end: false` stages bytes
and does not publish them. The next write continues at `offset`. `end`
defaults to true.

More than `bulk-delete-limit` removals (20) from one credential in
`bulk-delete-window-secs` (10) are held. The next `phux share rm` waits
until `phux share confirm ID`. Confirming one does not reset the window.

Each published file has a revision. The share has one sequence number in
`<state>/share/<name>.db`, increased on each publish and each removal.
The database tables are `files` (path, revision, sha256, size, mtime,
inode), `meta` (the sequence), plus `staging` for a write that has not
been published and `idem` for an idempotency key. A repeated write with
the same `--idempotency-key` returns the first answer.

There is no compare-and-swap in this version. The error `stale_revision`
is reserved and is not returned yet. There is no change feed on this
slice, so `cursor_expired` is reserved and is not returned either. A
publish's revision row and sequence bump are one database transaction,
and so are a removal's delete and sequence bump.

## Older builds

`Config`, `UplinkConfigEntry`, and the workload registry's `RegistryRecord`
refuse unknown fields. An older phux that reads a `config.toml` containing
`[share]`, or an uplink entry or registry record with a field it does not
know, rejects the whole file. It does not load the uplink client key or
any registry credential from that file. Share state stays in its own table
and its own database so a share write does not add a field to those
records. Adding `[share]` to a config file still means an older binary
will not start from that file until the lines are removed.
