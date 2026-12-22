# Decision Inbox

Contract v1.3 · 2026-12-21 · target architecture. The audit describes main at
`4cf219a13`. A client must negotiate support before using the operations below.

A decision is one request for judgment, with a stable identity across revisions.
For example, steering a proposed patch keeps the same row while the agent works.
When the patch changes, the row returns to Needs you. A second window still
showing the old patch cannot approve the new one.

## The cartridge is optional

Decision Inbox is off by default. The opt-in Cargo feature `decision-inbox`
on `phux` forwards to the participating work, TUI and Lua crates. Use the
default binary to disable it. This is a build boundary; hiding a palette entry
would leave background work and authority active. Include feature compatibility
in the keeper handshake so a default binary cannot reuse an enabled keeper.

* **Core** exposes exact subject identity, current observations, checked writes,
  durable receipts, scoped events and bounded reads. Each change must improve
  an existing consumer independently. Mail delivery, approval holds, provider
  questions, attach and missions must work with the cartridge absent.
* **Cartridge** owns the schema below, source correlation, suspension reducer,
  ordering, presentation and policy suggestions. Keep dependencies pointing
  toward core. No persistent triggers on mail, branches in the terminal drain,
  global input bindings or mandatory database migrations. A connection-local
  subscription must disappear with the enabled keeper.
* **Disable** stops new requests, subscriptions and rule execution. Preserve
  stored history and reconcile outstanding receipts before offering actions on
  re-enable. Native actions continue through their original gates throughout.
  A harness can keep its own UI, planning and feedback loop and use only the
  underlying primitives.

## One owner per fact

When enabled, the local work daemon (keeper) hosts the cartridge's identity,
revisions, suspension, ordering and receipts in `work/work-v1.sqlite`.
The terminal server owns live subjects, policy and execution. It projects
observations and validates effects.
All windows use the same operations. A paired client routes to the owning host
over existing QUIC/WSS connections; a replica cannot authorize an offline edit.
Keep the same division for mission and swarm views.

### Audit and migration

Paths below are relative to `crates/<crate>/src/` unless qualified.

| Current path and behavior | Change at the source |
| --- | --- |
| `phux-protocol/wire/frame/command/organization.rs` `InboxResolve` clears an imported session's intake mark. `phux-client/org/verbs.rs` retains `inbox_resolve`. | Preserve the wire alias and use `intake_resolve` for organization. Importing a session creates no decision. |
| `phux-work/coord/mail.rs` `send_mail`, `take_mail`, `read_mail`, `settle_mail`, `release_mail`, `ack_mail` track separate delivery facts. `phux/commands/coord/delivery.rs` `inbox_text` formats delivery. Harnesses consume mail differently. | Project explicitly addressed asks by message and recipient. Listing never takes a lease. ACK does not answer. Link steer mail to its parent; ordinary mail and delivery retries create no new ask. |
| `phux-server/state/approvals.rs` `open_approval`, `join_approval`, `close_approval` hold live `PendingApproval` waiters. `runtime/approvals.rs` `hold_command`, `decide`, `run_approved` enforce the hold. `phux-client/approvals.rs` `list` and `decide` use metadata and a confirmation read. | One row per hold, including joined waiters. Preserve requester, subjects, expiry, withdrawal and policy checks. An accepted decision confirms the disposition only; execution has its own result. Never serialize or resurrect a held command. |
| `phux-server/runtime/apps/terminal/agent_state.rs` `drain_state` skips declared writers; `prior_state` depends on hooks. `drain_ask_sentinel` and `retract_on_retained_exit` track transient signals. | Read current metadata across declared, detected and OSC sources. A blocked mark can support drill-down only. Retract it on exit or occupant change. Neither a title nor a prompt enqueue receipt proves a pending provider action. |
| `phux-server/runtime/commands/native_agent/questions.rs` `current` separates `pty_questions` and `provider_questions`. `examples/composition/question_inbox.py` `current`, `actionable`, `answer`, `recover` require a roster, per-subject calls and a private receipt file. | Carry the exact authority, conversation, question and revision internally. Recheck `matches_revision`, support and reservation before `respond`; correlate `receipt` after interruption. Move recovery into the daemon. Never type into a PTY as fallback. |
| `phux-work/coord/claims.rs` `take_claim` fences paths; `mission/start.rs` `task_paths` locates worktrees; `mission/state.rs` `project` derives run phase. `store.rs` `raise_signal` records objective signals. | Link context by durable keys. A lease, phase or signal grants no decision rights. Do not mirror the task list. |
| `phux-server/hooks/dispatch.rs` `fire` uses bounded `try_send`; `state/events.rs` `journal_gap_frame` signals lost history. `phux-lua/phux/events.rs` `watch` follows live events. | Use hooks to wake observers. Recover from an authorized snapshot and sequenced changes. A dropped hook must never lose a suspension. |
| `phux-lua/api/calls.rs` `install_calls` and `caps.rs` `check_call` mediate calls. General typing or execution grants are too broad for triage. | Add explicit read, rank and scoped action checks; deny unknown methods. |
| `phux-protocol/api/operations.rs` names `question.list`; `phux-work/wire.rs` `Envelope` is private, build-tagged and line-limited to 1 MiB. `phux-mcp/stdio.rs` handles JSON-RPC `tools/call`. | Extend keeper requests and bump `BUILD` on semantic change. Bound pages by encoded bytes. Expose one typed dispatcher to CLI and RPC. Keep private envelopes private. |
| `phux/commands/approvals.rs` `run_decision` and `phux-tui/attach/input_dispatch/approvals.rs` `picker`, `reviewed_decision` provide separate approval flows. `phux/commands/attach/local.rs` `attach_local` can exit on detach. | Reuse reviewed confirmation in a filtered view. For local drill-down use `phux-tui/attach/driver/native.rs` `run` with a verified terminal; return to the list on detach. |
| `clients/rune/src/inbox.rs` `items` prepends approvals to ranked waits; `next_jump` favors newest within rank. `question` can lose hook text on late join. `clients/rune/src/desk/inbox.rs` `listed_items`, `answer`, `decide`, `answer_delivered` merge separate paths; `clients/rune/src/desk/inbox/dismiss.rs` `dismiss_item` hides locally. | Replace the merge and independent jump order with the authorized list. Preserve delivery feedback. Keep local hiding separate from shared defer. Late join reads current structured text or shows an observation with no answer action. |

At cutover, reconcile current sources before serving the first snapshot. Use a
unique key scoped to authority, producer and logical ask. Include resource and
occupant generation where applicable. Correlate alternate signals by explicit
reference only. Prefer a live hold or provider question over its linked mail
and suppress a generic wait while a specific ask explains it. Two independent
asks in one pane remain distinct. Never match on text, row number or `@N`.
Legacy actions must invalidate the same row. Keep legacy output for old clients;
choose one backend per host, never concatenate old and new queues.

For legacy mail, only a recipient's `ask-*` threads qualify as observations.
Thread names carry no rights. Never infer a reply route or attach target from
mail. A linked decision supersedes the observation. Keep delivery/read state
independent of the decision's disposition.

### Adapter constraints

* Avoid `phux-client/agent/detect/snapshot.rs` `pane_evidence` on the list
  path: it reads screens. Batch structured records and asked flags, then call
  `current_over` for candidates. Keep provider option ids outside Lua; number
  duplicate labels and map the selected value back to the exact response.
* `coord::caller_address` is routing metadata. Keeper `service::decode` must
  reject an incompatible build before dispatch. Keep federation's existing
  method restrictions. Once live reads are enabled, `commands::socketless_verb`
  must permit an explicit socket for the whole decision flow.
* `tools/src/docs/check.ts` checks the default command map. Keep that check
  intact. Exercise the optional CLI separately with an isolated socket and a
  feature-enabled binary, for example `cargo run -p phux --features decision-inbox -- decision list --json`.

## Wire contract

Snake case JSON; successful documents carry `schema_version: 1`. v1.1 adds
bounded reads and recovery; v1.2 specifies activation, filters and watermarks;
v1.3 clarifies partial coverage and local authority.
Unknown actions are unavailable. Clients must preserve opaque identifiers and
integer precision.

```text
Decision {
  id: string, source: string, source_revision: u64, revision: u64,
  state: needs_you | in_progress | resolved | deferred,
  title: string, payload: Payload, artifacts: [string], urgency: u8,
  provenance: {host: string, session?: string, pane?: string,
               worktree?: string, harness?: string},
  actions: [{action: string, needs: [string], fails: [string]}],
  created_at_ms: u64, updated_at_ms: u64, value?: string
}
Payload =
  {kind: "choice", choices: [string]}
  | {kind: "free_text", prompt: string}
  | {kind: "approval", approval_id: string}
  | {kind: "diff", artifact: string}
  | {kind: "preview", before: string, after: string}
  | {kind: "table", columns: [string], rows: [[string]]}
```

`source` is stable across rework; the daemon binds its namespace to the caller.
Reserve `live:` for server projections and `mail:` for recipient records.
Resolve provenance against authenticated records before use.
Artifact strings reference immutable
versions within the authorized set. Refuse missing or changed versions before
apply. Never execute a reference or open an arbitrary path. Require distinct
choices and rectangular tables. Bound and sanitize display text. Unix milliseconds
are for display and ordering; concurrency uses revisions.

| Operation | Parameters | Success fields alongside `schema_version` |
| --- | --- | --- |
| `decision.list` | `{state?,source?,cursor?,limit?}` | `items`, `cursor`, `next_cursor`, optional `live_error` |
| `decision.get` | `{id}` | `item` |
| `decision.put` | `{source,source_revision,title,payload,artifacts,urgency,provenance,expected_revision?}` | `item` |
| `decision.act` | `{id,expected_revision,request_id,action,value?}` | `item` |
| `decision.events` | `{after?,limit?}` | `events`, `cursor`, `next_after` |

The proposed `decision` subcommand of phux has the grammar
`decision list|get|put|act|events [JSON] --json` with `-` for stdin.
`decision rpc` maps one JSON-RPC 2.0 request per line to those methods.
For example, `{"jsonrpc":"2.0","id":7,"method":"decision.list","params":{}}`
returns the document under `result` with the same `id`. Use standard protocol
errors and stable domain reasons in `error.data`. RPC ids correlate transport;
`request_id` identifies a mutation across connections.

`decision watch` follows `decision.changed` invalidations. Events contain
`{seq,id,revision,action,actor,item}` in sequence order; `item` is null for
mail invalidations. Response `cursor` is a numeric high-water mark. Resume
events from `next_after` (last scanned sequence), and pass the opaque string
`next_cursor` as the next list request's `cursor` until null.
Filter before paging or emitting identifiers. Subscribe before listing,
buffer changes, then refetch affected
items. Bind cursors to snapshot and scope. Relist on stale cursor, journal gap,
reconnect or permission change; discard inaccessible cached rows. Ignore older
revisions. Never infer Inbox Zero from a partial page or unreachable host.

The keeper watermark covers durable changes only. While a view is open, follow
native live invalidations and refresh the source snapshot. Merging live rows
into page one alone can put a low-priority hold ahead of an urgent later row.
Use one comparator across the combined results before display. `live_error`
marks incomplete coverage even if the durable list is empty.

## Transitions and effects

| Input | Precondition | Committed result |
| --- | --- | --- |
| First put | New authorized source, no expected revision | `needs_you`, revision 1 |
| `steer(value)` | `needs_you`, nonempty feedback and verified return route | `in_progress`; enqueue feedback once in the same transaction |
| Rework put | Same producer, `in_progress`, newer source revision and matching expected revision | Same id and creation time, replacement payload, `needs_you`, clear prior feedback from the current view |
| `choose(value)`, `answer(value)` | `needs_you`, listed choice or valid free text | `resolved` after confirmed response |
| `approve`, `deny`, `apply`, `resolve` | `needs_you`, advertised action and current subject | `resolved` after confirmed disposition; generic resolve cannot bypass a gated action |
| `defer` | `needs_you`, deferrable | `deferred`; no source effect |
| `undo` | Latest change reversible and still authorized | Restore preceding state in a new revision; never rewind history or retract delivered input |

Every change increments `revision` once. Check authorization first. Replay an
identical producer submission by source and source revision without reopening
the row, even after an action. For acts check the actor-scoped request receipt
before comparing revisions. Reject changed content under the same key and stale
writes. Two writers at one revision can commit at most one change.

Use the work store's transaction and operation pattern for row, transition,
receipt and invalidation. Persist a reservation before external dispatch; exclude
competing writers until reconciliation. On restart read the source receipt.
Unknown delivery stays suspended with side effects disabled. Never blindly
resend. Revalidate live holds after reconnect; withdrawn, expired or lost holds
close without approval. Durable producer waits resume by id. A fresh hold gets
a fresh identity. Store only necessary feedback and references, never credentials.

An inert proposal's `approve` records consent only. Show Apply only for an
advertised `apply`. There is no Ship action in v1. Never report a deployment
from a title or a resolved row; require an authenticated execution receipt.
For a producer waiting on approve, deny, choose or answer, deliver the result
once through its bound continuation, just as for steer. Distinguish accepted
delivery from completed work.

## Composition and permissions

Humans and harnesses use the same documents. Derive actor and scope at trusted
ingress. A caller-supplied pane, local socket access or `--as` alone cannot prove
an agent identity. Restrict producers to their own sources and readers to their
assigned subjects. Recheck policy, actor, occupant, expiry and source revision
at dispatch. Deny self-approval. Disable actions when identity cannot be proven.

The local keeper has one trust domain per OS user. Processes sharing that uid
can see the same inert work data. Never expose this unfiltered interface to
delegated or remote readers. Require a server-bound principal for isolated
access and external effects. A routing address cannot narrow the trust boundary.

`actions` describes the current caller's options. For example, approving needs
`approval.decide` and can fail with `denied`, `stale` or `expired`; steering
needs `mail.send` and can fail with `unavailable`. Report `conflict` on key
reuse and `uncertain` on missing confirmation. Tags explain requirements;
only native checks grant access.

Use the Lua `Meter` with a text-only empty environment and redacted metadata.
The general `Runtime::new` exposes privileged Rex libraries. Supply no host
functions. Listing is read-only. Filter selects visibility;
rank proposes urgency within the host's ceiling. Default order is descending
urgency, then oldest creation, then ascending id. Auto-approval requires an
explicit host grant for the rule, actor, subject and verb, plus the same checked
act and audit receipt as manual review. Target one current workload hold;
exclude credentials and human-only holds. On rule error
or budget exhaustion show the default queue and take no action.

Bare `decision`, TUI, Rune and mobile retain selection by id. Show Needs
you, In progress and Closed (resolved or deferred). `j/k` moves, Enter opens,
one explicit action approves when permitted, steer sends feedback, `z` undoes
a reversible change. One key opens the exact live pane and detach returns to
the selection. Refuse stale or unpaired targets; never reinterpret remote ids
locally. Local attach requires a server-projected `live:` record, local host,
exact `@N` and a fresh match of subject and occupant on the attach connection.
Voice input from hex or OS dictation feeds the same editable text.
If the revision changes mid-entry, quarantine remaining input until Escape;
never interpret stray dictation as shortcuts on the next row.

Keep runtimes in OpenCode, Pi, Claude Code and Codex. Compose with external
Psychoscript tools through structured calls. No new VM, speech engine, agent
runtime, fleet scripts or second database. Retire per-client ranking, duplicate
receipt journals and polling adapters as compatibility permits. Track production
and test line deltas separately; this RFC changes zero executable lines.

## Acceptance evidence required before cutover

1. Replay a deterministic transition model across restart at every commit and
   dispatch boundary. Cover steer, duplicate rework, stale undo, racing actors,
   expired holds, lost receipts and one delivery per request.
2. Feed the same ask through mail, hooks and provider state. Assert one row,
   untouched leases, no new authority and identical snapshots across clients.
   Repeat with two asks, a replaced pane, a revoked grant and a journal gap.
3. Exercise keyboard triage on a disposable paired PTY: review, steer, requeue,
   drill, detach, approve, defer, undo and reach Inbox Zero. Verify the source
   receipt and a second window after restart. Test unavailable hosts separately.
4. Start disabled, enable, suspend, disable, use native mail and approvals,
   then re-enable. Verify no cartridge callbacks, writes, grants or hidden
   listeners while disabled and no duplicate effects on recovery.
