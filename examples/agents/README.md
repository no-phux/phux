# Agent examples

[Driving terminals from scripts](../../docs/scripting.md) shows how to
create a pane, read its output, and run commands. These runnable examples
cover the interactions that need multiple steps:

| Example | What it shows |
| --- | --- |
| [`03-send-keys-and-wait.sh`](./03-send-keys-and-wait.sh) | Send input to a REPL and wait for text computed by the program, so the echoed command cannot satisfy the wait. Only exit 124 means timeout. |
| [`05-program-status.sh`](./05-program-status.sh) | Report status with [OSC 7501](../../docs/program-protocol.md) and read it through the CLI. |
| [`06-client.sh`](./06-client.sh) | Resume a watch from its cursor, find an agent question, and answer it. See [Build on phux](../../docs/building.md#read-and-answer-asks). |

Run `just examples-smoke`, or run an example with Bash after `just build`.
The examples use this checkout's `target/debug/phux` unless you set `PHUX`
to a different binary. They use a private home and socket and stop their
server on exit.

## Count panes across independent shards

For authenticated reporting use [signed fleet reports](../../docs/remote.md#signed-fleet-reports).
The Python example below demonstrates unsigned aggregation on trusted inputs.

[`fleet_summary.py`](./fleet_summary.py) is a read-only Python 3.9+ example.
Run it next to each small phux inventory. Give every collection round a fresh
ID. A parent reads one JSON line per expected child and emits the same shape,
so a region can combine local sockets, machines or smaller regions:

```sh
round=$(uuidgen)
{
  PHUX_SOCKET=/run/a/phux.sock python3 fleet_summary.py a "$round"
  ssh -T worker-b python3 fleet_summary.py b "$round"
} | python3 fleet_summary.py west "$round" a b
```

Only counts leave each leaf. Every terminal row counts, including `unknown`
shells. `blocked` counts pane states, not questions or completed tasks.
The leaf still runs `phux agent list --json` with its existing permissions
and a 30-second timeout. Keep each inventory below the protocol frame limit.
Parents retain only direct child names and counters. Use disjoint inventories:
count a hub or its satellites, never both. Labels do not authenticate peers
or detect overlap between subtrees. Use trusted collectors, authenticated
channels and transport deadlines; close the input at the end of the round.

Exit 0 means all expected inputs arrived without warnings. Missing children
at EOF or leaf warnings propagate `partial: true` and exit 1. Duplicate or
unexpected sources, mismatched rounds, invalid data and failed leaf commands
exit 2 without totals. A round is a set of observations, not an atomic cut.
Run `python3 -m unittest discover -s tests` here for the synthetic reduction
test (100 regions × 100 inventories × 1,000 pane observations).
