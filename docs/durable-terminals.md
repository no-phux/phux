---
group: automate
order: 1.7
nav: Terminals that survive retries
---

# Durable terminal creation

Create a terminal from a program that may crash or lose the answer halfway, and
find out afterwards what really happened.

To survive lost replies and restarts, the server's public workflow creates,
places and starts a terminal in one committed intention addressed by durable
keys instead of `@N`. Ask the connected server for its contracts:

```sh
phux api list
phux api describe terminal.create
```

| Intention | CLI | MCP |
| --- | --- | --- |
| Create, place, start | `phux terminal create --request-json JSON` | `phux_terminal_create` |
| Recover a receipt, no effects | `phux terminal operation` | `phux_terminal_operation` |
| Reconcile a resource | `phux resource show --json ^RESOURCE_KEY` | `phux_resource_show` |
| Read or wait for one execution | `phux resource execution --request-json JSON` | `phux_execution_result` |
| Read current questions | `phux api call question.list` | `phux_agent_questions` |

For the simple case, `phux terminal run` launches argv in a new terminal and
waits for it:

```sh
phux terminal run --session work -- make test
```

It exits with the child's status (128 + signal if signaled), 125 when
`--timeout` expires (the child keeps running), 126 on a confirmed launch
failure, and 1 when the outcome is unknown. The JSON `status` tells these
apart from a child exiting with the same number.

A full request, from the session's durable key in `phux ls --json`:

```sh
session=$(phux ls --json | jq -r '.sessions[] | select(.name == "work") | .key')
key=$(openssl rand -hex 16)
jq -n --arg session "$session" --arg key "$key" \
  '{session: $session, idempotency_key: $key, argv: ["/bin/sleep", "30"]}' |
  phux api call terminal.create --request-json -
```

- Argv runs directly in a **new** process: never shell source or typed input.
  Empty argv starts the default shell.
- An explicit `cwd` must be absolute and exist on the server; it never falls
  back to another directory.
- Membership, placement and launch intent commit together. A refusal starts
  no process; a failed launch leaves a committed `failed` execution.
- **Success means intent committed**, not process or task completion. Save
  `resource`, `execution_ref` and the key; `terminal_id` is a current handle,
  never a durable address.
- `phux api call` accepts `--request-json -`; pass requests on stdin to keep
  argv and environment out of the process list. Authorization still applies:
  `api list`/`api describe` need global `INVENTORY`, placed creation needs
  `CREATE` and `ORGANIZE` on the session, and lookup `INVENTORY` there.

## Lost replies and retry scope

After a timeout or unreadable reply the outcome is unknown. Read the receipt
first; lookup never launches or edits:

```sh
phux terminal operation --session "$session" --idempotency-key "$key"
```

Resending the identical request with the same key replays the receipt; the
same key with another payload is refused. Receipts survive reconnects and
restarts on the same authority for 24 hours or 10,000 newer ones. After that,
lookup reports `receipt_not_retained` (outcome `unknown`) and reusing the key
executes again. Beyond retained receipts there is no exactly-once guarantee:
reconcile with `phux resource show --json "^$resource"`, which works after
exit, restart and eviction and follows the latest activation.

## Headless process refusals

For [process commands](./resource-kinds.md#headless-processes), read
`error.code` on stderr. These checks run before connecting:

| Request | Exit | Code |
| --- | --- | --- |
| `create` with relative program or `--cwd` | 2 | `invalid_launch_argv` |
| `stop` with invalid operation ID or execution reference | 2 | `cli_error` |
| `stop` without confirmation (including piped stdin without `--yes`) | 2 | `confirmation_required` |

`create` and `operation` validate session and operation IDs after connecting.
An absent server can therefore return `no_server` (1) first. Client-side
identity errors after connection return `cli_error` (1). A failed lookup
leaves the launch outcome unknown.

## Exact execution results

```sh
phux resource execution --request-json "$(jq -c '{execution: .execution_ref, timeout_secs: 30}' receipt.json)"
```

Without `timeout_secs` it reads once; with 1 to 3600 it waits while the
execution is active. `observed` carries the state and outcome (exit, signal,
failed launch, lost). `superseded` means a relaunch replaced it;
`unavailable` means the evidence is gone. Neither means the process never
ran. A timeout exits 124; a settled read exits 0, with the process status in
`observation.outcome`.

**After a restart, `failed` or `completed` with `unobserved` does not prove
no process started.** The launch intent committed; durable evidence of the
process did not. Reconcile external effects before retrying them. While
`execution.persistence_pending` is set, the state shown is the last
committed one, not proof the process is still running.
