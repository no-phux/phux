# Decision Inbox signals and rules

Build `phux` with the `decision-inbox` feature. The default build leaves
the cartridge off. All `decision` subcommands below require that enabled
binary. No startup hook or background Lua worker is required.

`decision list --json` reads the local work queue, pending approval
holds and local question owners. OpenCode and Pi extensions, Claude Code
and Codex hooks, and the built-in detectors already report through the
[agent integrations](../../docs/agents.md). A shell can use `phux ask`
or [OSC 7501](../../docs/program-sequences.md). A blocked record or PTY
question lets you jump to the pane. It never authorizes keystrokes.
An SDK callback can offer a structured answer or choice. Select the
exact displayed label; the adapter sends the corresponding provider id.
Unsupported forms stay with their original owner.

Use `decision put` from a producer that wants rework. For example, give
`decision put - --json` this input:

```json
{"source":"review:build-42","source_revision":1,"title":"Ship build 42?","payload":{"kind":"diff","artifact":"build.diff"},"urgency":120,"provenance":{"host":"local","harness":"pi"}}
```

From a reviewer, substitute the returned id in `decision act - --json`:

```json
{"id":"REPLACE","expected_revision":1,"request_id":"review-42-a","action":"steer","value":"Include the rollback plan."}
```

Steering commits feedback to the original producer's mail and moves the
item to `in_progress`. OpenCode and Pi integrations can start a turn when
idle. Claude Code reads at its next mail hook. Codex and shells can run
`phux mail read`. After rework the producer repeats the put with the same
source, `source_revision: 2`, `expected_revision: 2` and the updated content.
Retry that exact put safely. A generic `done` signal cannot specify which
artifact changed. Mail delivery alone never closes the item.

## Rules

Pass the text of [attention.lua](attention.lua) as `rule` in the JSON
parameters. Here is a shorter read-only example:

```json
{"rule":"return {hide=item.state == \"resolved\", urgency=180}"}
```

Each evaluation sees only `item.kind`, `state`, `source`, `harness`,
`urgency` and `may_approve`. Return a table with optional boolean `hide`,
integer `urgency` (0–255) and boolean `approve`. Hiding and ranking
affect this view only. A fresh environment has no file access, commands,
standard library or mutable state shared with other rows. The rule is
limited to 16 KiB of text, 20,000 instructions and 512 KiB of Lua memory.
On `rule_error`, discard any earlier pages: the response restarts at the
first page in default order. Continue without the failed rule.

For conditional approval, pass a rule directly to `decision act` for
one **reviewed live hold**, using its exact id and revision. This one-shot
invocation delegates only the caller's approval for that hold to the
supplied rule. RPC cannot delegate to a rule. There is no unattended
approval worker. For example:

```json
{"id":"live:approval:REPLACE","expected_revision":1,"request_id":"review-42-b","action":"approve","rule":"return {approve=may_approve and item.kind == 'approval'}"}
```

Only a noncredential hold from an identified workload is eligible.
The server still checks the caller's unheld permissions. A missing or
false rule result refuses the conditional act; list never approves.
Credential releases require the existing interactive review path.

Refresh live rows on reopen or after activity. Keeper events alone do
not cover all terminal or approval changes. A `live_error` means coverage
is incomplete. Live actions use their native single-use hold or question
receipt. The keeper cannot replay a live success if its reply was lost.
A missing live row alone does not prove success. After unknown delivery,
check the original owner and receipt. Never retry uncertain input.
