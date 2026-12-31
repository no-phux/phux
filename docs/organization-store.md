---
group: internals
order: 2.5
---

# The store

The server keeps its sessions, tabs and blocks in one SQLite file, so that they are there again after a restart.

[Session organization](./organization.md) · [where it is](./reference/files.md#state)

## Commit before publication

```text
request + who asks → what changes → one transaction → memory → effects, events, reply
```

A refusal changes nothing. [One transaction](../crates/phux-server/src/org_store/v2/mod.rs)
has every record that changed, what its creator keeps beside it, the receipt
and the place in the journal. A crash leaves all of it or none. When the store
can't be written, the request is refused and memory stays as it was.

The same request sent again under the same operation id gets its receipt, and
nothing happens twice. Another request under that id is refused. Receipts are
kept for a day.

One server has a store: it holds a lock file beside it. A second one refuses to
start on it, also on another computer that shares the home. An upgrade hands the
lock from one program to the next, so no other server can come between.

What a program shows is not in it. Lines that a terminal printed are kept only
with [`[restore] scrollback`](./recovery.md#kept-scrollback), beside the store.

## Older and newer versions

A field or a kind that this version does not know is kept as it is, so an older
phux can open the store of a newer one and lose nothing. If the store says that
it takes a newer version to read it, the older one refuses it and changes
nothing.

## Damage

Opening checks every page and every record. What can be put right with
certainty is. Otherwise the damaged part is set aside as it was, the least that
is safe takes its place, and the server says so on each start until the person
has seen it. If that can't be done either, the file is refused unchanged. There
is a copy for each day in `backups/`, and one from before each change of format.

## Activations and reconciliation

An upgrade hands the running programs to the next server. After any other end
they are gone, and the next server starts again what
[may be started again](./recovery.md#what-starts-again). A program is never
started twice: where it is not certain that the one before has ended, the block
waits for a person.

### A lost run

[`before.rs`](../crates/phux-server/src/server/before.rs) settles each run that
an earlier server left. It looks for the program by its recorded identity, never
by its process id alone, and gives it half a second to be gone.

| What it finds | The run |
| --- | --- |
| The program is gone | Ended, and nobody saw how |
| It is still there | Lost |
| No word whether it was started | Lost |

- No new run starts on a lost one: `may_be_running`.
- The server goes on looking for a program that is still there, and the run has
  ended once that has. No restart is needed for it.
- Closing the block, as `phux kill` does, ends the program too, if it is certain
  that it is the one on record. It is asked first and then made to.

So a lost run needs neither a guessed `kill` nor an edit of the store. The
[test with a killed server](../crates/phux/tests/server/life.rs) goes through it.

## What came from phux 1.x

The first start on the usual socket reads the store of 1.x, `org/v1.sqlite3`,
and begins with its sessions. It never writes to that file.
