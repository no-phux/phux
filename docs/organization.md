---
group: internals
order: 2
---

# Organization and execution

The server records what runs and where it belongs. Clients display that arrangement as tabs and panes.

[Concepts](./concepts.md) · [The store](./organization-store.md) · [Protocol](./protocol.md)

<a id="records-handles-and-arrangements"></a>

## Sessions, tabs and blocks

Everything on a screen or behind it is a block: a terminal, a web page, an
agent, or what [anybody's creator](./creators.md) makes. The server knows who
made it, where it is and how it ended, and never what it is.

- A block belongs to exactly one session. It is in one spot of one tab, or in
  none, and then its record says why.
- A tab is a tree of splits. The part of a split's first side is a whole number
  from 1 to 9,999 of 10,000, and a tree has at most 64 levels. A tab is never
  empty.
- A session orders its tabs. One that is ephemeral ends with the last thing in
  it. The intake session can't be closed.
- A block bound to another lives, moves and ends with it.
- A key names a record forever. `@N` is a short number on one computer.
- Every record has a revision of its own, so changes to two tabs don't collide.
  A request names the blocks it is about, never the whole arrangement.
- Moving a block keeps its identity and its program. It takes the right to
  organize the block, the tabs that change and the session it goes to. A grant
  on a session holds for all that is in it, so anyone but the owner is refused
  a move after which a connected guest could do more with the block.
- A locked tab keeps at least one block that stays, whatever is closed or moved.
  Closing the session closes it all the same.
- Focus, selection, scroll and zoom belong to each client. No request takes over
  a person's focus.
- A tab without a name has none in its record. Clients work out a title.

[The model](../crates/phux-core/src/block/mod.rs) has these records, and
[its rules](../crates/phux-core/src/block/rule.rs) name everything that can be
wrong with one.

<a id="slot-tabs"></a>

### Several blocks in one spot

Every spot is a stack of blocks, usually of one. One shows, and the rest go on
at the same size. A stack is one unit for splits, zoom and swaps. When the one
in front goes, another takes its place, and with the last one the spot closes.

The front that is stored is what a fresh client shows.
[`phux slot next|prev`](./reference/cli.md#phux-slot) changes it, a client's own
[keys](./reference/keys.md) change only that client.

<a id="close-intents"></a>

## Closing and undoing

A close names a block, a tab or a session, and is planned whole: it ends all of
it, with what is bound to it, or is refused and ends nothing. Each needs the
right to terminate.

- It can give a time to undo. Until then nothing has ended. Whoever puts the
  block somewhere else meanwhile keeps it.
- Asked for only what is empty, it is refused while a program runs in it.
- What another computer has not confirmed yet is kept as owed, and is asked
  again.

A request that only organized things can be undone too, as long as what it
changed is still as it left it. Other changes meanwhile don't matter.

Closing the last block of an ephemeral session can't be undone: the session ends
with it.

## The same request again

A request has an operation id. Sent again under it, it gets the first answer,
and nothing happens twice ([open a terminal only once](./durable-terminals.md)).
A change is on disk before anyone hears of it
([the store](./organization-store.md#commit-before-publication)).

## Missions

A mission is a session with a goal and a list of tasks, for several agents
that work on one thing over hours. `phux mission` comes with the plugin phux
Missions, which is off until you turn it on:

```sh
phux plugin enable mission
phux mission new "Ship the login page"
phux mission add "fix the redirect" -m "It loses the query. Prove it with just test."
phux mission start 1 claude-code     # a new tab with an agent that does task 1
phux mission --watch                 # who does what, who asks you, what is done
phux mission board                   # the same as a tile with buttons
```

The goal and the tasks are [values kept at the session](../crates/phux/src/commands/verbs/mission/record.rs),
under `mission` and `mission/N`. They are there after a restart of the server,
who may read the session reads them, and they go when the session is killed;
`phux kill` names the open ones in its question. Two that write at once cannot
overwrite each other: each write names the revision it read.

What a task's block does is not kept. It is read from the block at that moment,
so it can't be out of date:

| The block | The task |
| --- | --- |
| none yet, or gone | `open` |
| none, and a person took it | `taken`, with who |
| asked for, not known yet | `starting` |
| runs, and says nothing of how it goes | `running` |
| its agent works | `working` |
| asks a person | `asks_you`, with the question |
| its agent waits for words | `idle` |
| its agent says that it finished | `says_done` |
| ended or lost | `stopped`; press Enter in it to start it again |
| its creator or computer can't be reached | `away` |
| was killed, and that can still be undone | `closing`; `phux reopen` brings it back |

An agent that `phux mission start` or the board started stays when it ends, as
with `phux spawn --retain`: the board says how it ended, such as "ended with code
3", and what it printed can be read. The next start of that task takes it away,
as the start of any task does for those that are done or dropped. It also ends a
`closing` one of that task for good, so that an undo can't bring back a second agent.

A block of any creator can do a task (`phux mission take N --block TARGET`), and
one of another session too.

`done` is written by `phux mission done` alone. With a command after `--`, phux
runs it and writes `done` only if it ends with 0, with the command, the time it
took, the commit, whether the files were those of the commit, and the block it
was typed in. phux waits for it as long as it takes. Otherwise the
task stays open and says which check failed. Without a command the board says
"not checked", and who said that it is done, if that is not who did it. A task
that nobody had taken shows who finished it.

An agent is told the number of its task and to read it with `phux mission show`.
The brief is on no command line, and no shell reads it.

### The board as a tile

`phux mission board` opens a block of the [creator `phux.mission`](../crates/phux/src/commands/verbs/mission/creator.rs).
It is a [document that acts](./creator-documents.md), so each client that shows
documents shows it. It has no settings to say which mission: it shows that of the
session it is in, also after it was moved to another one.

| Button | What it does |
| --- | --- |
| Start | `phux mission start` with the integration of `--with`, in the folder where the board was opened. Without `--with` and with several integrations there is no such button |
| Take | You do the task yourself, in no block |
| Done | The task is done, and not checked: a button runs no command. `phux mission done -- CHECK` proves it |
| Reopen | Takes back Done, or `phux mission drop` |

A button acts as the owner for whoever may press it. So it needs the rights that
the command needs: `organize`, and `create` too for Start, both for the session: a right to the
board alone presses nothing. As every method that changes something, it needs `input` too. Who may see the board
reads the goal, the tasks and their briefs. What blocks of other sessions ask and say is left
out of it.

### The next task by itself

`phux mission auto 2`, or the button on the board, lets the board start the lowest
open task whenever fewer than two blocks do tasks. It is off unless you turn it
on. The board does it, so one has to be open: the command opens one, and closing
it, or moving it to another session, ends it. Only one board of a mission has the
switch. `phux mission auto off` or Stop ends no agent.

An agent works as you, and who may `organize` the session may write tasks. So:

- it starts the tasks that were open when you turned it on, and those that you
  add. What somebody else adds or changes is listed as "not in it" until you take
  it in. Read a brief that you did not write before you do: Brief on the board,
  which also shows a long title whole. If you read one there and it changes, the
  line of the button says so. `phux mission auto 2` takes the tasks as they are when it is
  typed, whatever `phux mission show N` said before;
- an agent that starts so gets the title and the brief as they were at that yes,
  and nothing that was said of the task. If somebody changed them meanwhile, before the start
  or before the agent read them, it gets nothing, and the board stops. What the
  agent reads later, such as the board or other files, is not held to this;
- only you turn it on, not a guest or a paired device. But a program in a block of
  yours counts as you: an agent can turn it on, and add tasks that then start, and
  so can a guest who may type into a shell here or start one;
- who may press the other buttons can stop it;
- a task that was begun is never started again by itself.

With Start, or `phux mission start`, you are there: that agent reads the task as
it stands when it looks.

After a start the board waits for a sign of work, a line said or two minutes,
before it starts another. What becomes of a task that it started:

| | |
| --- | --- |
| It is done or dropped | The next one starts |
| Its check fails, or its agent asks you | It keeps its place, and nothing answers for you |
| Its block ends, is gone, or does not start | It stops, and says which task and why |
| Its title or brief is changed | It stops |
| Its agent is idle, or says that it finished, for two minutes with the task open | It stops. A usage limit looks like that: phux can't tell it from other silence |
| Its agent works, however long | Nothing. A block that does not say what it does counts as working until it ends |
| Its computer or creator can't be reached | It keeps its place |

When it stops, agents that work go on. Go on starts with the tasks that are open
then, looks after those that still work, and gives the place of one that went
quiet to the next. An idle agent that you started keeps its place, and the board
says that it waits for it. An upgrade of the server keeps the switch on. After a
restart it is off, for [a record is no permission](#what-may-start-again).

## Mail and claims

The [work store](../crates/phux-work/src/lib.rs) of mail and path claims has one
keeper writer per store on its host. Operation ids deduplicate mutations. Both
are advisory ([agents](./agent-reference.md#mail-and-path-claims)).

## Mail and path claim receipts

The [coordination CLI](../crates/phux/src/commands/coord.rs) includes
`schema: "phux.coord/v1"` and `schema_version: 1` in these `--json` results.

| Command | Other fields | Meaning |
| --- | --- | --- |
| `mail send` | `mail`, `operation_id`, `scope`, `replayed` | A retry with the same operation id and payload returns the original message. |
| `mail read` | `reader`, `mail` | An array of messages. `--peek` leaves read status unchanged. |
| `mail ack` | `mail` | One message acknowledged by this recipient. |
| `claim take` | `holder`, `claim` | `claim.outcome` is `granted` or `conflict`. On conflict, `claim.claims` lists the blocking claims, the command exits 1 and the caller acquires nothing. |
| `claim renew` | `holder`, `claims` | The same paths and sharing mode with a new deadline. |
| `claim release` | `holder`, `released` | The number of paths released. |
| `claim list` | `claims` | Live claims matching the filters. |

A [message](../crates/phux-work/src/coord/mail.rs) carries `id`, `thread`,
`from`, `to[]`, `body`, `created_at` and the reader's `read_at`/`acked_at`;
a send receipt proves neither read nor acknowledgment.

A [claim](../crates/phux-work/src/coord/claims.rs) carries `path`, `holder`,
`exclusive`, `fence`, `note` and `expires_at` (Unix seconds). Save the fence
from `claim.claims[0].fence`; it covers every path acquired together. A
second `take` never renews the first, even from the same pane. An old fence
cannot touch a successor's lease: release returns `released: 0`, renew exits 1
with `claim_not_found`. Never substitute a fence from `list` during cleanup.
For a handoff, stop writes, release the original grant, and have the next
worker take a fresh one. Process exit leaves the lease until expiry.

<a id="restore-and-executable-authority"></a>

## What may start again

A record of a program is no permission to run it. After a restart the server
starts by itself only what the person has installed or allowed now:

- a shell, in its last folder;
- an agent whose conversation phux knows, with the command line that its
  integration has now, not the one that was stored;
- a program that said how to take it up again, if the config trusts it.

Any other command waits for its owner, who sees all of it first: Enter in the
pane, or `phux relaunch --approve-raw @N` outside of phux. There is no way
around the question, and an agent can't answer it.
[What starts again](./recovery.md#what-starts-again).

An upgrade is no restart: it hands the running programs to the next server.
