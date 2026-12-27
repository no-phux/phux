---
group: internals
order: 2
---

# Organization and execution

The server records what runs and where it belongs. Clients display that arrangement as tabs and panes.

[Concepts](./concepts.md) · [Protocol commands](./protocol.md)

## Records, handles, and arrangements

Use the [identity terms](./concepts.md) consistently. On reconnect, a client
validates authority, record key and activation, rather than adopting whatever
object now has the same number.

- Every resource belongs to exactly one session. Moving it keeps its identity
  and process, and takes along what is bound to it: an agent conversation, a
  document its program publishes. Any of those that had a place gets a tab in
  the destination, in the same transition. Removing the last member of an
  Ephemeral session deletes the session in the same transition; the Intake
  session cannot be deleted.
- A move needs `ORGANIZE` on the resource, its session and the destination,
  by `RESOURCE_MOVE` or the older `MOVE_RESOURCE`. A grant on a session holds
  for all that is in it. So a 2.0 server refuses a move by anyone but the
  owner when somebody could do more with the resource after it. A 1.x server
  does not.
- An arrangement is presentation, not membership. It names only members of
  its session, and moving a member prunes its old entries atomically.
- Splits are binary, with finite ratios strictly between zero and one.
- Focus, selection, scroll, zoom and the shown slot tab are client-local. A
  shared layout edit never takes over a person's focus.
- A locked tab (`ARRANGEMENT_LOCK`, feature `TAB_LOCK`) refuses any close,
  move to another session or `ARRANGEMENT_REPLACE` that would empty or drop
  it, with no change. A replace carries locks over by tab id, so a client that
  does not know the flag cannot clear it. A pane that is already closing does
  not keep a tab, a pane on another host does. `SESSION_KILL` overrides locks;
  a natural exit is not a close.
- `ARRANGEMENT_REPLACE` writes the whole document, so a client redoes its own
  change on a fresh read before each write and keeps what others did since
  its copy was read. New panes both added to one tab all go in; when both
  changed a tab in any other way it writes nothing and says so.
- A tab without a name is shown by its position and written back without one.

The pure [core apply](../crates/phux-core/src/apply.rs) owns these invariants
and [arrangement validation](../crates/phux-core/src/arrangement.rs) owns tree
validity.

### Slot tabs

A leaf can hold several terminals as slot tabs: one shows, the rest keep
running at the slot's size, so switching never reflows. A slot tab holds one
terminal, never a subtree.

- The leaf's own entry is the default tab; `tabs` holds the others in strip
  order and `shown_at` places the default. Older clients see only the default;
  an older server loads the record without the extra tabs, leaving their
  terminals running unarranged.
- A client writes tabs only when the server advertises `SLOT_TABS`.
- A replace from a client that does not know tabs carries them over by leaf
  entry id, then the default's member key. Explicit placement wins; a removed
  slot leaves its tabs unarranged, not closed.
- A member appears once per arrangement, tabs included. Losing the default
  promotes the next tab; losing the last collapses the leaf and its split.
- A slot is one unit for split, zoom, swap and move. `name:G.P` counts slots;
  `@N` names any tab. `kill` and `tag` take `name:G` as every tab of every
  slot in `G`; other commands take what each slot shows.
- The stored default is what a fresh attach and older clients show. It moves
  only on add, remove, reorder, or [`phux slot next|prev`](./reference/cli.md#phux-slot);
  attached client keys ([keys](./reference/keys.md)) change only that client.

## Ensuring a named session

`SESSION_ENSURE { operation, name, lifetime, attrs, launch }` requires the
`SESSION_ENSURE` capability and current create authority. The host resolves
the name and journals the exact result; `COMMITTED.session` is the durable
key and `ensured_created` separates a new session from an existing one.

An existing session is never reseeded or changed. A new session and optional
first launch commit atomically; `SESSION_CREATE` remains separate and refuses
an occupied name. Replaying the operation returns its original resolution
even after deletion or name reuse, refusing another request or actor; current
connection policy still applies before replay. Older peers are unsupported:
never fall back to lookup followed by create.

## Close intents

| Request | Target | Reply |
| --- | --- | --- |
| `KILL_RESOURCE` | live handle and bound descendants | close committed by the serving host |
| `KILL_RESOURCES` | host-local groups; keeps an emptied persistent session | keyed replies per id |
| `CLOSE_TAB_RESOURCES` | host-local groups; keeps an emptied persistent session; needs its feature bit | forwards satellite groups without waiting |
| `RESOURCE_TERMINATE` | handle, instance and activation | `Accepted` confirms admission; lifecycle events report the effect |

`KILL_RESOURCE_IF` checks allocation instance for delayed cleanup.
Closing panes never deletes a persistent session, even when it closes the last
one; an Ephemeral session still ends with its last member. Ending a session
is a request of its own and needs `TERMINATE` on that session:
`SESSION_KILL`, which overrides locks, `SESSION_DELETE`, or `HOLD_CLOSE` with
`end_session`. Making a persistent session Ephemeral lets it end, at once when
it is empty, so that needs `TERMINATE` too, with or without panes in it:
clearing its `phux.session.keep_empty/v1` mark needs `TERMINATE`, and
`SESSION_SET_LIFETIME` to Ephemeral needs `ORGANIZE` and `TERMINATE`. Clients
older than `SESSION_KILL` delete an empty session by clearing that mark, so
they need `TERMINATE` for it. An older server or satellite still deletes a
persistent session when one `KILL_RESOURCES` names all its members. Every
close is planned
first; admission and teardown use the same plan, and children close before
parents. A lost reply leaves the outcome unknown: reconcile from the serving
host's state and receipts ([retries](./protocol.md)).

A close waiting out its undo time is off for a pane placed in a tab again or
moved to another session. A session whose wait ends stays if someone opened a
terminal in it meanwhile; only what was closed ends. When the store refuses the
write, the close is tried again for about three minutes, then given up: the
session stays, and the clients in it get an uncorrelated `UNAVAILABLE` error.
Across an upgrade a close goes on with the time it has left, and can still be
undone. An older phux forgets it: those panes run on in no tab.

## Commit before publication

Commit the transition, receipt and journal position before mirroring memory,
launching work or publishing a reply. The
[organization store](./organization-store.md#commit-before-publication)
owns durability, retry retention and stale-writer fencing.

## Activations and reconciliation

A hot handoff can preserve live PTYs; a cold restart cannot. Startup
[reconciliation](./organization-store.md#activations-and-reconciliation)
checks process identity and preserves uncertainty as **Lost**, never
implicitly relaunching a possibly live process. Executor persistence retries
record evidence, not execution.

## Missions

A mission is a session with a goal and a list of tasks, for several agents
that work on one thing over hours:

```sh
phux mission new "Ship the login page"
phux mission add "fix the redirect" -m "It loses the query. Prove it with just test."
phux mission start 1 claude-code     # a new tab with an agent that does task 1
phux mission --watch                 # who does what, who asks you, what is done
phux mission board                   # the same as a tile with buttons
```

The goal and the tasks are [values kept at the session](../crates/phux/src/commands/two/mission/record.rs),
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
| ended or lost | `stopped`; `phux relaunch` starts it again |
| its creator or computer can't be reached | `away` |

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

`phux mission board` opens a block of the [creator `phux.mission`](../crates/phux/src/commands/two/mission/creator.rs).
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
the command needs: `organize`, and `create` too for Start. Who may see the board
reads the goal and the tasks. What blocks of other sessions ask and say is left
out of it.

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

## Restore and executable authority

Importing dormant records is not permission to run them. Restore creates a new
execution; it never resurrects the old PTY.

- **Plain shell restore** admits only the current host's default-shell argv
  and its current injected defaults. Matching records return to the semantic
  shell template; a changed shell binary, extra task arguments or foreign
  environment requires exact raw approval. Another interactive shell listed
  in `/etc/shells` with at most `-l`, `--login` or `-i` returns as that shell
  in its last directory, without its saved environment.
- **Terminal `agent_session` resume** keeps inert integration provenance and
  native identity. The executing host resolves its currently enabled template;
  a disabled template, changed owner, invalid identity or archived environment
  cannot fall back to the archived argv. The native identity environment
  variable is derived from that current template; matching archived identity
  data is not arbitrary environment trust.
- **ACP `native_launch` restore** must match the exact argv, cwd, backend and
  provider of a current enabled host template, with no archived environment
  additions. A changed or disabled template refuses the saved executable.
- **Raw intent** requires a distinct local-owner decision. `phux relaunch
  TARGET --approve-raw` prints the complete archived and concrete execution
  recipes, then asks interactively (no `--yes` bypass). The desktop app's
  **Review Archived Raw Execution…** command opens the complete scrollable
  recipe and a separate approval button.
- Preparation is inert. The server retains one exact proposal on its original
  non-delegated Unix-owner connection, binding operation, resource, revision,
  current host incarnation, argv, cwd, environment, structured native spec and
  resume identity. Altered content, another operation/target, disconnect,
  cold restart or changed revision cannot reuse it. Import and readiness never
  grant executable trust. A remote/phone/browser/delegated caller cannot
  approve raw intent; unsupported peers refuse rather than replaying it as a
  fresh spawn. `HELLO_OK.server_caps.features_ext2.ARCHIVED_LAUNCH_ADMISSION`
  is required before sending an ordinary archived relaunch. Missing proof
  means no send, not a client-side raw fallback. On peer replacement,
  previously possible sends remain Unknown; never-sent intents report
  NotSent. A hub also checks the current executing satellite connection's
  proof; its own advertised capability never stands in for the satellite's.
  Exact owner reviews are not forwarded, and actorless archived forwarding is
  refused.
- An accepted relaunch reports admission, not successful execution. Retry the
  exact operation only for reconciliation; never replay an unknown effect as a
  fresh operation. Existing live engines carried by a real hot handoff are not
  cold relaunches. Provider permission requests still require their own
  explicit interactive answers; recipe approval does not answer them.

The host enforces this, not an archive trust flag. Fresh explicitly requested shell/argv launches remain separate authorized
operations.

## Durable inspection

Activation records and creation receipts carry an optional launch diagnostic
(stage and OS errno only, never argv, path or environment) and a
`persistence_pending` flag. With `DURABLE_RESOURCE_INSPECTION`,
`GET_ORGANIZATION` can filter by a durable resource key and return that one
row. Field ids are in the [wire schema](./spec/wire-schema.json).
