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
