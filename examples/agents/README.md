# Answer an agent from a script

[`06-client.sh`](./06-client.sh) starts a private server, resumes a watch from
its cursor, finds an agent's question and answers it. See
[Build on phux](../../docs/building.md#read-and-answer-asks).

Run `just examples-smoke`, or run the script with Bash after `just build`. It
uses this checkout's `target/debug/phux` unless you set `PHUX` to a different
binary, and stops its server on exit.

For typing, waiting and reading a pane, see
[shell scripting](../../docs/scripting.md).
