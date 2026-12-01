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
(`/home`, `/Users`), system directories (`/etc`, `/usr`, `/bin`, `/sbin`,
`/var`, `/System`, `/Library`, `/private`, `/proc`, `/sys`, `/dev`,
`/boot`, and the Windows directories `Windows`, `Program Files`, and
`ProgramData`), and any path with a `.git` component (`.GIT`, `git~1`,
and the spellings HFS+ treats as `.git` count).

`phux share create notes --path ~/phux-shares/notes` creates the directory
and prints those lines, plus who can use the share. It does not edit
`config.toml`. Add the lines and start the server again. While `enabled`
is false, `ls`, `read`, `write`, `rm`, and `changes` do not run.

`SHARE` stays on the server's existing endpoint. There is no new port and
no new bind.

## Access

adding a [[share]] makes it read-write for all joined machines.

The owner and the local socket can use a share. A hub also names the
machines in `[[satellites]]`. `phux share ls` and `phux share create`
print that list: `owner`, `local`, then each enabled satellite. They only
read the satellite registry. Mapping a full join onto the `SHARE` command
is a later change; until then the wire command is still the owner socket.
A credential that cannot call `SHARE` gets no change-feed rows.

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
above. A move, when one is added, has to pass that check for both the
source and the destination.

The server opens the folder from `/` with `openat(O_NOFOLLOW)` on each
component, and holds that directory descriptor. A symlink swapped in for a
component does not redirect the read or the write.

## Read and write

`phux share ls notes` lists the top of the share. Until a scan finishes,
it warns that the share is not baselined. `phux share ls notes
--prefix dir` lists that directory. `phux share read notes note` writes
the bytes to stdout. `phux share write notes note` reads stdin, and
`--from FILE` reads a file. `--if-absent` refuses when the name already
exists. `phux share rm notes note` removes a file, not a directory.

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

Each published file has a revision. The share has one sequence number in
`<state>/share/<name>.db`, increased on each publish and each removal.
The database tables are `files` (path, revision, sha256, size, mtime,
inode), `meta` (the sequence), `changes` (the journal below), plus
`staging` for a write that has not been published and `idem` for an
idempotency key. A repeated write with the same `--idempotency-key`
returns the first answer and does not append another journal row.

There is no compare-and-swap in this version. The error `stale_revision`
is reserved and is not returned yet.

## Change feed

`phux share changes notes --after 0 --wait 60` returns journal rows whose
sequence is greater than `--after`. It answers as soon as one exists, or
with an empty list when `--wait` elapses. `--wait` is at most 60 seconds.
`--limit` is at most 1000 rows; the default is 100. `--json` prints the
answer. The next call passes the answer's `cursor` as `--after`. That
cursor moves past rows the feed withheld.

A row is `seq`, `path`, `op`, `rev`, `sha256`, `size`, `actor_credential`,
and `ts`. `ts` is Unix time in milliseconds. `op` is `create` (the path
was not tracked yet), `write` (a publish replaced a tracked file), `rm`
(a removal through phux), or `external` (the scanner noticed a change).
`edit` and `mv` are reserved and this version does not emit them.
`actor_credential` is the caller's credential id. It is empty for the
owner on the local socket, and empty for a row the scanner appended. A
credential with a share grant sees only paths that grant covers. A read
grant and a read-write grant both see those rows. A grant on another
folder, or on a prefix that does not cover the path, sees nothing, and
another caller's credential id is blank.

The server keeps a row for 7 days or among the newest 100,000 rows,
whichever set is smaller. A cursor older than that is
`cursor_expired`, with `oldest` set to the smallest sequence still held
(or the share's current sequence when the journal is empty). A cursor
ahead of the share's sequence is the same answer. List the share again,
then resume with `--after` set to `oldest - 1` so the oldest row is
included. The JSON field `cursor` is the sequence to pass as `--after`
next, including rows the feed withheld.

When at least one share is configured, the server walks it every 30
seconds and compares each file with the table. No shares means that timer
does not start. One pass journals its rows together. A tracked file whose
bytes changed, a file that appears after
the first walk, and a tracked file that disappeared are `external`. The
first complete walk records files phux did not write and does not journal
them. The walk does not follow a symlink. `.git` and `.phux-share` are
not reported. A path in the feed is a share-relative path; a row that is
not one is dropped. A credential that cannot call `SHARE` gets no rows. The owner principal
on the local socket is the only reader that sees every path and every
credential id. Any other principal, including a missing or unknown one,
sees only paths its grant covers, and nothing when it has no grant.

Dropping the connection abandons a wait. The wait does not remove rows.

## Older builds

`Config`, `UplinkConfigEntry`, and the workload registry's `RegistryRecord`
refuse unknown fields. An older phux that reads a `config.toml` containing
`[share]`, or an uplink entry or registry record with a field it does not
know, rejects the whole file. It does not load the uplink client key or
any registry credential from that file. Share state stays in its own table
and its own database so a share write does not add a field to those
records. Adding `[share]` to a config file still means an older binary
will not start from that file until the lines are removed.

## Remote channel

A share key and a full-join satellite dial `phux-share/1`. That channel is
not the owner socket and it does not send `Command::Share`.

```sh
phux host ticket --share-only notes/docs --access rw
phux host join --share-only -
phux share pull notes/docs ./docs
phux share push ./docs notes/docs
```

`pull` and `push` dial the share uplink's certificate. A grant on `a`
covers `a` and `a/...`, and does not cover `A`, `ab`, or `ab/x`. An empty
prefix covers the whole folder.

Adding a configured share folder makes it read-write for every machine
whose satellite entry says `link = "full"`, unless that machine is
excluded. That is not owner access. A share key implies nothing else.
A path outside the grant, or a write on a read-only grant, is refused.
