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
inode), `meta` (the sequence), plus `staging` for a write that has not
been published and `idem` for an idempotency key. A repeated write with
the same `--idempotency-key` returns the first answer.

There is no compare-and-swap in this version. The error `stale_revision`
is reserved and is not returned yet.

## MCP

`phux mcp` serves `phux_share_ls`, `phux_share_read`, `phux_share_write`,
`phux_share_rm`, `phux_share_edit`, `phux_share_grep`, and
`phux_share_changes`. They call the same client as `phux share`. While
`[share] enabled` is false, each tool returns `share disabled`.

`phux_share_write` with `if_absent` true creates a file. A `base_rev` on
write or edit reads the current revision and, when it differs, returns
`stale_revision` and `current_rev`. Applying that write waits on S05: a
matching revision returns `not yet available` and does not change the file.
Grep waits on S05. The change feed waits on S06.

A sandboxed agent is started with `PHUX_SHARE_KEY` set to a non-empty UTF-8
value. That process exposes the share tools only. An empty, blank, or
non-UTF-8 value refuses to start and does not fall open to the owner
catalog. `PHUX_SHARE_KEY` today only limits which tools are exposed. It
does not scope access until S07. Share-key mode currently sends
`Command::Share` over the owner Unix socket, with no credential check, and
it rejects a caller-supplied `socket`. The hand-off with mail and claims
is in [agents](./agents.md#hand-off-through-a-share).

## Older builds

`Config`, `UplinkConfigEntry`, and the workload registry's `RegistryRecord`
refuse unknown fields. An older phux that reads a `config.toml` containing
`[share]`, or an uplink entry or registry record with a field it does not
know, rejects the whole file. It does not load the uplink client key or
any registry credential from that file. Share state stays in its own table
and its own database so a share write does not add a field to those
records. Adding `[share]` to a config file still means an older binary
will not start from that file until the lines are removed.
