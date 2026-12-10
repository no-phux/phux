# Native composer qualification

The initial native qualification enters a draft through the UIKit editor,
waits for a fresh input-ready observation, then queues the real Send control
once. Queue acceptance is not handler execution or delivery. It never resends
after acceptance, including after readiness recovers.

Success requires all of these:

- A validated, settled `delivered` receipt whose matched draft took the clear
  branch: same text, not composing, `cleared:true`, no pending delivery.
- An empty native editor and empty, nonpending composer.
- The closed composer output marker in both the live terminal and the same
  presented selected-grid tree captured for qualification. An encoded command
  echo or receipt alone cannot replace execution and presented output.

A settled `refused` or `unknown` receipt is a terminal qualification failure,
not a reason to wait until the report deadline. Invalid forensic evidence
also fails closed. The existing failure latch prevents later readiness or a
later successful connection from overwriting that failure. The draft is kept;
there is no automatic replay or changed timeout.

## Bounded cause evidence

The retained probe's `composer_delivery.last_result` has only:

- `delivery_id`: positive submission correlation ID.
- `outcome`: `delivered`, `refused` or `unknown`.
- `same_text`, `composing`, `cleared`: exact settlement facts.
- `code`: the producer's optional numeric protocol code, null or an integer
  from 0 through 65535. Unknown numeric codes are preserved, not reclassified.
- `ready_before_submit`: readiness observed immediately before the runtime
  call, retained with that submission rather than sampled at settlement.

The native queue can be accepted while ready and execute after a resize has
retired the published replica. Readiness is queried again by the runtime's
actual submission path. The engine can advance independently between
queries: **neither the pre-submit observation nor a numeric code proves
local-versus-server refusal origin**.

No draft, raw producer error, endpoint or credential is copied into this
allowlisted evidence. The strict Swift decoder rejects extra keys, malformed
IDs/codes, numeric stand-ins for booleans and inconsistent clear decisions.
This instrumentation retains more cause evidence for a later failure; it
does not prove the cause of an older artifact that discarded its code.
