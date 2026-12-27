# Qualification connection diagnostics

Simulator qualification retains `rune-connection-diagnostics.jsonl` and
`resume-rune-connection-diagnostics.jsonl` from an opt-in subscriber that records
connection and attempt numbers, monotonic elapsed milliseconds and fixed phase and
end labels. It never records host names, endpoints, identities, raw errors, frames,
terminal text or clipboard data, and normal and device launches leave it off. The
files separate dialing, HELLO, inventory and deadline events even when the main
thread is slow.

## Connection and TLS stages

Stages precede their operation within the existing dial budget:

| Label | Meaning |
| --- | --- |
| `dial_plan_started`, `dial_plan_ready` | Planning, separate from the WebSocket lane |
| `ws_resolve`, `ws_tcp_connect` | WebSocket address and connect steps |
| `ws_tls_config`, `ws_tls_handshake` | TLS setup and handshake (omitted for plain WS) |
| `ws_upgrade` | Upgrade sent; only a successful HTTP upgrade adds `ws_upgraded` |

A 2.0 connection writes the same rows, and these besides:

| Label | Meaning |
| --- | --- |
| `over_quic`, `over_ws`, `over_iroh`, `over_ssh`, `over_link`, `over_socket` | What carries this dial |
| `answered_two`, `answered_old` | Whether a 2.0 or a 1.x server answered |
| `beside_old` | The dial that follows goes to a 2.0 server beside that 1.x one, two ports on |
| `hello_deadline` | Connected, but no answer to HELLO in time |
| `end_old`, `end_nonsense` | Only a 1.x server is there; what came is no protocol 2 |

Its `topology_*` rows are the host's first list. `input_injected` is input that
went out for the first time, and `input_refused` input that was not taken or
may not have arrived. The address and the reason in words are in the app's message, never here.

A last stage names the interrupted operation, never its cause or a readiness
guarantee. Held device-key TLS callbacks (`tls_sign_started`, `tls_sign_returned`)
appear only inside an existing `AttemptTrace` scope, so library-created tasks,
Quinn's background tasks included, emit nothing and the labels promise no complete
QUIC coverage. A returned callback also covers refusal, CSR signing is separate,
and no key, message, signature or error bytes are recorded.

## Enrollment trace

Enrollment owns its trace identity before the blocking runtime exists, so it needs
no consumer task-local scope. The same five-field rows record fixed `enroll_*`
phases for validation, planning, CSR preparation, connection, request write, reply
read, close drain, decoding and chain validation, plus typed deadline, refusal,
authority-change, unreachable, stalled and exchange-failure labels emitted before
user-facing sanitization. A last phase names the interrupted boundary, not its
cause, and Swift key creation before the Rust call stays outside the trace.

Each enrollment emits one finite sequence through the existing monotonic identity
allocator, so it cannot collide with consumer attempts. An enrollment-only trace
can describe a failed run but never satisfies inventory readiness, and later
inventory cannot erase an enrollment failure.

## Seal and retain

The initial file is copied after the owned app is terminated for the
saved-identity relaunch, and the resume or failure file after owned simulator
shutdown, before deletion. Immediately before termination the collector requests
one final OS background transition, and the fixture's native callback seals the
writer and atomically publishes a create-new, owner-only `.status.json` receipt
with its event count and a sticky write-failure flag. Valid JSONL alone cannot
certify capture, so a missing, failed or mismatched receipt invalidates
preservation, and incomplete `.status.pending` bytes stay invalid evidence rather
than becoming a receipt.

Preparation can fail before any terminal surface or bridge exists: only that
awaited branch latches the original error, finalizes capture synchronously and
writes its `preparation_failed: true` report after finalization returns, so
teardown requests no competing seal. Copies never overwrite earlier evidence, and
`connection-diagnostics.json` records each copy's SHA-256, strict JSONL, field,
phase and timing validation and retention status. A missing, malformed or
nonquiescent trace fails diagnostic preservation after an otherwise successful
qualification, while an original app failure stays primary.

## Unvalidated failure files

If qualification or teardown fails, the collector also tries a separate
`UNVALIDATED-native-failure/` capture after its exact owned simulator has shut down
and before deletion, recovering files published while a blocking health query kept
a report waiter from seeing them. It covers the same initial and resumed reports,
Liquid Glass, OS background and foreground receipts and final seal acknowledgement,
and retries none of them.

The allowlist is fixed: eight `rune-*.json` scene files (`qualification`, `tree`,
`input-gate`, `glass`, `background`, `foreground`, `lifecycle`, `probe-state`) plus
the active capture's `.status.json` and `.status.pending`, with the process's
initial or `resume-` prefix. Scene files can predate the failed step, so presence
alone does not bind them to it. Pairing configuration, preferences, keys and other
container files are never collected.

### Probe state and composer delivery

`rune-probe-state.json` is the probe's latest atomic, best-effort snapshot, written
only when its fixed state changes: closed composer steps, booleans and numeric
frame and uptime observations, never draft contents or raw errors. UIKit dispatch is
separate from Rune's queue acceptance, so a dispatched but rejected control fails
once without retry, and queued is not delivered. Composer presence is explicit:
pending false with a retained draft cannot by itself tell never-submitted from
refused or unknown delivery.

The optional `composer_delivery` snapshot adds the active draft's pending delivery
ID and last matched settlement — `delivered`, `refused` or `unknown`, text
equality, composing flags and whether it took the guarded clear branch — with no
submitted text or refusal message; absent evidence is null and malformed evidence a
fixed invalid flag. Only a new submission resets the result, IDs are runtime-local,
and only the active owner's draft is exported, so this is one bounded observation
for the single-send probe, not a journal or proof of an edit's cause.

### Before-seal background receipt

Because failure cleanup's seal handshake replaces `rune-background.json`, the
collector first moves any existing acknowledgement, unread, into an exclusive
`UNVALIDATED-before-seal/` directory inside the owned container, then keeps it after
shutdown as `rune-background.before-seal.json` with the active process prefix, so
the seal cannot erase the original lifecycle receipt. Only that fixed file is read
from the staging directory, under the same safety checks and quiescence
requirement.

### Receipt and file limits

- `receipt.json` labels every copy **UNVALIDATED** with its original byte length
  and SHA-256, or records a missing or rejected file. Malformed reports and absent
  trees stay forensic failures, never accepted reports or rendered-input proof.
- Copies are exclusive and private: symlinks (directory ancestors included),
  hardlinks, nonregular, foreign-owned and changing sources are rejected, capture
  follows no symlink while opening directory components, and without producer
  quiescence from shutdown no native bytes are copied.
- Each forensic source is limited to **16 MiB**: larger sources are rejected by
  `fstat` before reading, reads are bounded to 16 MiB plus one byte to catch
  concurrent growth, and overflow is rejected rather than truncated, while other
  allowlisted files and owned deletion proceed.

This capture never overwrites normal retained reports or an earlier forensic
capture, and the original host or app exception stays primary even when
preservation fails: it repairs diagnostic loss, not the qualification.

## Evidence boundary

The original report is authoritative, since later recovery cannot replace a failed
report or inject its resumed witness. These traces measure elapsed time, not CPU
time or a proven cause of delay, and nothing here changes a connection budget,
retry policy, acceptance rule or qualification criterion.

### Server-side diagnostics

The fixture also enables `phux_server::publication_diagnostics` labels in its
existing `server.log` for native capture, session and spawn queues, replacement
bootstrap and publication activation, where an activation refusal, a gone actor and
the one-second final-capture deadline stay distinct.

`phux_server::enrollment_diagnostics` adds field-free events with a local trace
number, elapsed milliseconds and a closed phase enum: `Incoming` before admission
is polled, `HandshakeStarted` with its outcome, then stream acceptance, request
reception, queued and started work, issued or refused results and joined or failed
async work, and finally delivery start, write completion, FIN queued and an
acknowledged, peer-stopped, failed or deadline outcome. Write completion means Quinn
accepted the bytes rather than the peer receiving them, and acknowledgement does not
prove the phone validated the chain. The events carry numeric transport snapshots
only, never addresses, credentials, raw errors or payloads, and the existing
budgets and qualification assertions are unchanged.

See [Native qualification](./docs/qualification.md) for the owned fixture.
