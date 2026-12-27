---
group: internals
order: 9
---

# Decision Inbox

The default build leaves the inbox off. From a checkout, run the `decision`
command with the optional `decision-inbox` feature:

```sh
cargo run --locked -p phux --features decision-inbox -- decision list --json
```

Higher urgency comes first, then older requests. Steer moves a request to
**In progress**. When the producer publishes a new revision, it returns to
**Needs you**. Undo cannot retract delivered input or reverse a command. A
partial list means live decisions could be missing.

Scripts and other clients use the same calls. For example, from that checkout:

```sh
cargo run --locked -p phux --features decision-inbox -- decision list --json
cargo run --locked -p phux --features decision-inbox -- decision act - --json <<'JSON'
{"id":"ID","expected_revision":7,"request_id":"review-42","action":"steer","value":"Show the smaller patch"}
JSON
cargo run --locked -p phux --features decision-inbox -- decision watch '{"after":42}'
```

Use the item's `id`, `revision` and advertised `actions`. Give each new
operation a fresh `request_id`. Check the current item after a lost reply;
never replay an uncertain live effect. The `decision rpc` command accepts one
JSON-RPC 2.0 request per line, for example
`{"jsonrpc":"2.0","id":1,"method":"decision.list","params":{}}`.
Follow `next_cursor` for remaining pages. The numeric `cursor` is the
journal watermark: pass it as `after` to `decision.events` or `watch`.
`decision.changed` carries `{id, revision, seq}`. Refresh on changes, gaps
and reconnects. Live approvals and agent state also require a native watch
subscription; a quiet journal alone cannot establish Inbox Zero.

See [Decision Inbox signals and rules](../examples/lua/attention.md) for live
sources and Lua rules, and the [contract](./rfcs/decision-inbox.md) for the
complete lifecycle.
