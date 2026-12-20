---
group: connect
order: 1
---

# Signed work assignments

Use `phux fleet assign` to request one launch at a named authority. The
origin operator chooses **one fixed launch profile** and explicitly runs
`apply`. An assignment carries no shell text, environment, session selector
or argument overrides. Transport can be an authenticated pipe or controlled
offline transfer. There is no background listener.

## Provision the two sides

Generate a dedicated assignment key on the issuer with
`phux fleet keygen --key dispatcher.key`. Keep it separate from reporting
keys and away from workers. Transfer its public key through your trusted
administrative channel. On the origin, obtain the durable authority with
`phux api list --json` (`authority`) and the destination session key with
`phux ls --json` (`sessions[].key`). Share the authority and versioned
profile name with the issuer.

Create a private directory outside the checkout for operator-owned files.
Inside it, run `mkdir -m 700 reservations` once and create `launch.json`
with mode 0600, replacing the three placeholders:

```json
{
  "issuer": "lab-dispatch",
  "public_key": "VERIFIED_DISPATCHER_PUBLIC_KEY",
  "target": "DURABLE_AUTHORITY",
  "profile": "check-v1",
  "session": "DURABLE_SESSION_KEY",
  "cwd": "/",
  "argv": ["/bin/echo", "worker ready"],
  "max_age_seconds": 900
}
```

To run the same profile as a [headless process](./resource-kinds.md#headless-processes),
set `"kind": "process"` in the local policy before admission. The default
is `"terminal"` for compatibility. Changing the kind for an already
reserved operation fails. A process has no terminal stream or placement.

The operator controls the executable, its dependencies, working directory,
server environment and credentials. Use a new profile name for a changed
recipe: the issuer signs the name, not the underlying files. Never accept a
policy or ledger supplied with the assignment. Protect their parent paths
and use a single persistent ledger for the authority. Restrict the issuer
to work it may start repeatedly; every new ID can request another launch.
Use OS isolation and external resource limits for untrusted workloads.
Same-user processes can access the owner socket and change local files.

## Issue, admit and recover

On the issuer, set `TARGET` to the authority above. Save the original
signed document. Expiry is in Unix seconds, at most 24 hours from issue;
the origin also enforces its own maximum age.

```sh
phux fleet assign --key dispatcher.key --issuer lab-dispatch \
  --target "$TARGET" --profile check-v1 --operation "$(openssl rand -hex 16)" \
  --expires-at "$(($(date +%s) + 600))" > assignment.json
```

On the origin, review the request and select the intended server and
trusted policy. Pass one signed JSON document on stdin (maximum 4096 bytes).

```sh
phux fleet apply --policy launch.json --ledger reservations < assignment.json
phux fleet recover --policy launch.json --ledger reservations < assignment.json
```

The server checks its normal permissions. `apply` reserves the operation
before attempting launch. The reservation binds the signed payload and
resolved policy. A changed payload or policy under the same ID fails.
Reapplying identical valid work only looks up the existing launch record.
`recover` requires the original reservation and permits expired assignments
for lookup only. It cannot create a reservation or launch work.

Success returns the assignment ID, derived idempotency key and
launch record. Use `receipt.execution_ref` for the
[exact execution result](./scripting.md#exact-execution-results).
The record confirms that the server accepted the request. Expiry is checked
before submission; the server may commit later. A crash after reservation
can leave **no launch and no record**. Missing or evicted records, timeouts
and lost replies require reconciliation. Keep the original signed document,
policy and ledger. Never clear a reservation or issue a replacement just
because lookup failed. Rolling back, duplicating or replacing the ledger
defeats its protection. This is local admission, without cross-host failover
or a distributed exactly-once guarantee.

## Fleet JSON results

Each successful `phux fleet` command writes one JSON line without a
`--json` flag. Exit 0 means success. Exit 1 still returns a partial report
or aggregate. Exit 2 indicates an error.

| Command | Fields |
| --- | --- |
| `keygen` | `public_key` |
| `assign` | `assignment` (`schema: "phux.assignment/v1"`, `issuer`, `target`, `profile`, `operation`, `issued`, `expires`) and `signature` |
| `apply`, `recover` | `schema: "phux.assignment.receipt/v1"`, `operation`, `target`, `session`, `idempotency_key`, `lookup`, `receipt` (terminal or process). `lookup: true` means the request used an existing reservation. |
| `report`, `combine` | `report` (`schema: "phux.fleet/v1"`, `source`, `round`, `oldest_unix`, `newest_unix`, `leaves`, `partial`, `counts`) and `signature` |
| `verify` | `schema: "phux.fleet.verified/v1"`, `round`, `oldest_unix`, `newest_unix`, `leaves`, `partial`, `missing[]`, `degraded[]`, `counts` |

Times are Unix seconds. `expires` must exceed `issued` by 1–86,400 seconds.
Use 1–80 ASCII letters, digits, dots, underscores or hyphens for `source`,
`issuer` and `profile`. A `round` has 32 hex digits. An `operation` must
also be lowercase and nonzero.

For [signed reports](./remote.md#signed-fleet-reports), `counts` lists
`working`, `blocked`, `idle`, `done` and `unknown`. A local report counts
as one leaf. `missing` names absent children and `degraded` names children
that reported partial coverage. Both lists are sorted. No observations,
a future timestamp or an observation older than `max_age_seconds` fails
verification. Limit the reporting policy to 1 MiB and each input record
to 4,096 bytes including its required newline.
