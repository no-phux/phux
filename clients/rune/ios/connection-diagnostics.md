# Qualification connection diagnostics

Simulator qualification retains `rune-connection-diagnostics.jsonl` and
`resume-rune-connection-diagnostics.jsonl`. Its opt-in subscriber records only
connection/attempt numbers, monotonic elapsed milliseconds and fixed phase/end
labels. It records no host names, endpoints, identities, raw errors, frames,
terminal text or clipboard data. Normal and device launches do not enable it.
The files distinguish dialing, HELLO, inventory and deadline events even when
the main thread is slow.

Within the existing dial budget, `dial_plan_started`/`dial_plan_ready` separate
planning from the WebSocket lane's `ws_resolve`, `ws_tcp_connect`,
`ws_tls_config`, `ws_tls_handshake`, `ws_upgrade` and `ws_upgraded`. Stages
precede their operation; only a successful HTTP upgrade emits `ws_upgraded`.
Plain WS omits TLS stages. A last stage identifies the interrupted operation,
not its cause or a readiness guarantee.

Held device-key TLS callbacks emit `tls_sign_started` and `tls_sign_returned`
only when their calling task has an existing `AttemptTrace` scope. The signer
is shared by QUIC and WSS, but library-created tasks (including Quinn background
tasks) do not inherit that scope. Unscoped callbacks emit no rows; these labels
do not promise complete QUIC or library-offloaded signing coverage or guess an
attempt's identity. Returned includes signing refusal, not just success; CSR
signing is separate.
The interval includes the platform callback and surrounding scheduling, not
exclusively Secure Enclave CPU time. No key, message, signature or error bytes
enter these rows. A synchronous platform signer can block its current-thread
runtime beyond a timeout: these observations do not change or preempt it.
Older captures remain valid; none of these stages certifies inventory or input.

Enrollment now owns an explicit trace identity before its blocking runtime is
created; it does not depend on a consumer's task-local scope. The same five-field
rows record fixed `enroll_*` phases for validation, planning, CSR preparation,
direct/relayed connection, request write, reply read, close drain, decoding and
chain validation. Typed outer deadline, refusal, authority change, unreachable,
stalled and exchange-failure labels are emitted before user-facing sanitization.
The last phase identifies the interrupted boundary, not its underlying cause.
No native key bytes or signing payloads are recorded; Swift key creation before
the Rust call is outside this trace.

Each enrollment emits a finite, one-shot sequence; the streaming capture itself
is not a hard byte-limited buffer. Enrollment uses the existing monotonic
identity allocator, avoiding collisions with later consumer attempts. An
enrollment-only trace can describe a failed run but cannot satisfy inventory
readiness, and later inventory cannot erase an enrollment failure.

## Seal and retain

The initial file is copied after the owned app is terminated for saved-identity
relaunch; the resume/failure file is copied after owned simulator shutdown,
before deletion. Immediately before termination, the collector requests one
final OS background transition. The fixture's native callback seals the trace
writer and atomically publishes a create-new, owner-only `.status.json` receipt
with its event count and sticky write-failure flag.

Even a whole lost write leaving valid JSONL, or a lost final write with no later
event, cannot certify capture. A missing, failed or mismatched completion receipt
invalidates preservation. The collector also waits for the existing post-seal
native background acknowledgement before terminating the process. Incomplete
`.status.pending` bytes are retained as invalid evidence, never promoted into a
completed receipt.

Preparation can fail before any terminal surface or consumer bridge exists.
Only that awaited preparation-failure branch latches the original error, calls
synchronous capture finalization, then publishes its failure report with
`preparation_failed: true` **after finalization returns**. The copied report is
the post-seal acknowledgement for this branch. With that exact report and a
completion receipt, teardown does not request a competing background seal.
This claims no rendered frames or OS lifecycle success; successful consumer
runs still require the normal background acknowledgement. Missing, pending,
failed or mismatched completion and empty traces remain invalid.

Copies never overwrite earlier evidence. `connection-diagnostics.json` records
each copy's SHA-256, strict JSONL/field/phase/timing validation and retention
status. A missing, malformed or nonquiescent trace fails diagnostic preservation
after otherwise successful qualification; an original app failure always remains
the primary error.

## Unvalidated failure files

If qualification or teardown fails, the collector also attempts a separate
`UNVALIDATED-native-failure/` capture after successful shutdown of its exact
owned simulator and before deletion. This recovers files published while a
blocking health query prevented a report waiter from observing them. The same
boundary covers initial/resumed reports, Liquid Glass, OS background/foreground
receipts and final seal acknowledgement; it does not retry any of those steps.

The fixed allowlist is `rune-qualification.json`, `rune-tree.json`,
`rune-input-gate.json`, `rune-glass.json`, `rune-background.json`, `rune-foreground.json`,
`rune-lifecycle.json`, `rune-probe-state.json`, and the active connection capture's `.status.json` and
`.status.pending`. Native files use the active process's initial or `resume-`
prefix in the forensic directory. Scene files can predate the failed step;
their presence alone does not bind them to that step. Pairing configuration,
preferences, keys and arbitrary container files are never collected.

`rune-probe-state.json` is the simulator probe's latest atomic, best-effort
snapshot, written only when its fixed state changes. It contains closed composer
steps, booleans and numeric frame/uptime observations, never draft contents,
identities, endpoints or raw errors. UIKit dispatch is separate from Rune's
queue acceptance; a dispatched-but-rejected control fails once, without retry.
Queued is not executed or delivered. Composer presence is explicit: absent does
not mean a draft cleared. Pending false with a retained draft cannot distinguish
never submitted, refused and unknown delivery on its own.

The optional `composer_delivery` snapshot adds the active draft's pending delivery
ID and last matched settlement: fixed `delivered`/`refused`/`unknown` outcome,
text-equality and composing flags at settlement, and whether that settlement took
the guarded clear branch. It contains no submitted text or raw refusal message.
The Swift collector accepts only these exact keys, number/boolean types and
outcomes; absent evidence is null, malformed evidence becomes a fixed invalid flag.

The last result survives later edits, so a cleared result with a nonempty draft
distinguishes subsequent repopulation from a guarded non-clear. Only an actual
new submission resets it; failed Send attempts and unmatched/duplicate receipts
do not. IDs are runtime-local, not globally unique. Only the active owner's draft
is exported: null does not prove no receipt happened, and a new submission can
erase an unseen result. This is a bounded latest observation for the one-send
probe, not a lossless delivery journal or evidence of the cause of an edit.

An action-result snapshot's `report_before_action: true` means its report fields
were read **before** that action; editor flags describe the current UIKit editor.
Only a later frame observation (`report_before_action: false`) can witness the
resulting composer state. Counters do not cause per-frame writes. This file
changes no readiness validator, deadline or acceptance requirement; missing,
failed or later snapshots never replace an original qualification outcome.

Failure cleanup's seal handshake replaces `rune-background.json`. Before that
handshake, the collector moves an existing acknowledgement into an exclusive
`UNVALIDATED-before-seal/` directory inside the owned container, without reading
its bytes. After shutdown it retains that file separately as
`rune-background.before-seal.json` (with the active process prefix), so the later
seal acknowledgement cannot erase the original lifecycle receipt. The staging
directory is not an extra source allowlist: only its fixed background file can
be read, with the same safety checks and quiescence requirement.

`receipt.json` labels every copy **UNVALIDATED**, with its original byte length
and SHA-256, or records a missing/rejected file. Malformed reports and absent
trees remain forensic failures, never accepted reports or rendered-input proof.
No JSON is repaired, parsed into replacement evidence or fed back to acceptance.
Copies are exclusive and private; symlinks (including directory ancestors),
hardlinks, nonregular files, foreign-owned files and changing sources are rejected.
The constructor canonicalizes its trusted output path, like the CLI, so macOS
temporary-directory aliases work for direct callers too. Untrusted source paths
are never canonicalized; capture still opens directory components without following
symlinks, including any replacement of the canonical output after construction.
If shutdown does not establish producer quiescence, no native bytes are copied;
the receipt records that limitation and rejects every file.

Each forensic source is limited to **16 MiB**. Larger sources are rejected by
`fstat` before reading; every read is bounded to 16 MiB plus one overflow byte
to detect concurrent growth. Overflow is rejected, never truncated or copied as
a complete capture. Other allowlisted files and owned deletion still proceed.
This is only a forensic retention limit, not a native qualification/report
acceptance limit; it changes no assertion, input rule, deadline or retry.

This capture never overwrites normal retained reports or an earlier forensic
capture. The original host/app exception remains primary even when preservation
fails, and owned deletion still runs. It repairs diagnostic loss, not simulator
responsiveness, connection budgets, qualification criteria or a failed release.

## Evidence boundary

The original report remains authoritative: later automatic recovery cannot
replace a failed report or inject its resumed witness. These traces measure
elapsed time, not CPU time or a proven cause of scheduling delays. They change
no connection budgets, retry policy or rendered-input criteria.

The fixture also enables fixed `phux_server::publication_diagnostics` labels in
its existing `server.log`: native capture, initial session/spawn and replacement
bootstrap queues, and publication activation outcomes. An activation refusal,
a gone actor and the existing one-second final-capture deadline are distinct;
the generic pump warning is not itself proof of a timeout. These extra debug
events are off in normal info-level server logging and contain no identities
or payloads.

The same isolated fixture explicitly enables `phux_server::enrollment_diagnostics`.
Field-free root events carry a local trace number, monotonic elapsed milliseconds
and a closed phase enum. `Incoming` is recorded when the listener receives a
connection, before its admission future is polled. `HandshakeStarted` and its
complete/failed/deadline outcome distinguish admission scheduling from the server
handshake. These early phases cover all incoming QUIC connections before ALPN is
known; they do not claim enrollment or client-side handshake completion.

For the enrollment ALPN, the same number continues through stream waiting/
accepted, request reading/received/failed/deadline, work queued/started,
issued/refused and async work joined/task failed. The existing request admission
budget covers both stream acceptance and request reception. The worker-completion
and join boundaries distinguish work duration from delayed runtime resumption.

Delivery records its start, write completion, FIN queued, and final acknowledged/
peer-stopped/failed/deadline outcome. Write completion means Quinn accepted the
bytes, not that the peer received them. FIN queued precedes waiting for stream
acknowledgment. Acknowledgment does not prove the phone validated or saved the chain.

Server handshake completion and delivery start/write completion/final outcome
include only fixed numeric snapshots: UDP sent/received datagrams, sent stream
frames, received ACK frames, lost packets, congestion events/window and RTT in
microseconds. Request failure/deadline also retains a snapshot before close.
Quinn's connection lock is released before logging. Pending handshakes expose no
connection statistics; no 0-RTT behavior is introduced to obtain them. Counter
deltas describe observed transport progress, not a proven network or scheduler cause.

These sparse debug events are off in normal INFO logging. They record no addresses,
credentials, raw errors or payloads. Logging is synchronous and can itself affect
scheduling; elapsed intervals are not pure CPU or network timings. The existing
10-second server handshake/request, five-second reply and 15-second client
exchange budgets, protocol behavior and qualification assertions are unchanged.

See [Build and qualify](./README.md#build-and-qualify) for the owned fixture.
