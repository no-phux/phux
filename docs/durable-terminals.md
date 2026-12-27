---
group: automate
order: 1.7
nav: Terminals that survive retries
---

# Open a terminal only once

Open a terminal from a program that may crash or lose the answer halfway, and
find out afterwards what became of it.

Make a key first, and keep it until you have the answer:

```sh
key=$(openssl rand -hex 16)
phux spawn --json --session work --retain=1h --idempotency-key "$key" \
  -- make test > made.json
```

If the answer is lost, send the same command with the same key. The server opens
nothing more and answers with the terminal it opened then, with `replayed: true`.
`block` is null when that terminal has gone since. `phux new --json`, `phux kill`
and `phux signal` take a key in the same way.

- **A key is for one request.** The same key with other arguments or by another
  caller is refused with `outcome_unknown` and `cause_code: "operation_reused"`,
  and nothing is done.
- **It is good for 24 hours,** also through a restart of the server. After more
  than 10,000 newer requests it can go sooner, but not in the first two hours.
  Then the same command opens a new terminal.
- **An answer says that the terminal is there,** not that its work is done.
- The command starts directly, not in a shell, and nothing is typed. When it
  cannot start, `spawn` exits 1 with `spawn_failed`.

## Wait for the end

`@N` is a number for typing. In a program use the key of the terminal, which
never means another one:

```sh
block=$(jq -r .block.id made.json)
phux resource wait --json --timeout 10m "^$block"
```

| `outcome` | Exit | What it means |
| --- | --- | --- |
| `exited` | 0 | `exit` has the `status` of the program, or the `signal` that ended it |
| `gone` | 1 | The terminal is not kept any more, and nobody knows how it ended |
| `timed_out` | 124 | It still runs. Ask again: nothing is lost meanwhile |

`--retain` keeps a terminal after its program ended, so that you can still ask.
`phux resource show --json "^$block"` tells the same without waiting. `lost`
as the `state` of a block means that the server ended before the program did:
check what it did before you run it again.
