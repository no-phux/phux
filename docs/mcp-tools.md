---
group: automate
order: 4
nav: MCP tools
---

# MCP tools

Use `phux mcp --schema` to see the exact input and output types for your installed version.

[Set up MCP](./agents.md#mcp) · [Find a tool by CLI command](./reference/parity.md) · [Pane results](./compatibility.md#mcp-pane-results)

## Look up a tool

An MCP client can request `tools/list`. From a shell, use `jq` to search
the same catalog without running a tool:

```sh
phux mcp --schema | jq -r '.[].name'
phux mcp --schema | jq '.[] | select(.name == "phux_run") | .inputSchema'
```

Read the whole schema. For example, `phux_run` lists only `command` in
`required`. Other rules change what a valid request looks like:

```text
phux_run
  ├─ command
  ├─ exactly one of target or resource_id
  └─ background: true → also supply idempotency_key
```

Use `properties` for types and limits, `anyOf` and `not` for combinations,
`if` and `then` for conditional requirements, and `$defs` for nested types.
An annotation describes a tool's effects. It grants no permissions.

## Select a pane

Use `phux_ls` to find the pane. Check its host and current contents before
writing. Replace `@7` with the ID you found. These are the arguments to
`phux_snapshot`:

```json
{"resource_id":"@7","tail":20}
```

If the pane is an idle shell you control, you can run `phux_run` with:

```json
{"resource_id":"@7","command":"pwd"}
```

Check `isError` before reading `structuredContent`. For background calls,
use a fresh nonzero 32-digit hex `idempotency_key` and check
`phux_operation_status` in the same adapter process. A successful lookup
can report a failed operation. See [delivery and recovery](./agent-reference.md#mcp).

## After an update

An agent keeps the tool server it started with. When the phux server moves to a
new protocol major, the first call fails with `phux_updated` and the installed
phux answers from then on: call again, and list the tools again, because they may
differ. If the installed phux is still the old version, the error names it.
Update it with `phux update`; leave the server running.

## Runtime limits

The server checks the current state as well as the request. A valid
request can still fail if a pane closes or a question changes.

| Tool | What to check |
| --- | --- |
| `phux_agent_answer` | Use the current question ID and either `choice` or `text`. Set `allow_unlisted: true` only for text outside the offered choices. The CLI also limits answers to 4096 UTF-8 bytes. |
| `phux_ask` | Omit empty suggestions. `elapsed_seconds` counts whole seconds already spent waiting. `surface` (`@N`) names a document the person opens to answer. On a 2.0 server `wait: true` returns the person's `answer`, or fails after `timeout_secs`. |
| `phux_wait` | `until` or `regex` takes precedence over `idle_ms`; `tail` and `output_only` scope the match as `phux wait` does. Set a deadline: `timeout_secs: 0` checks once, omission waits indefinitely. |
| `phux_watch` | Set `timeout_secs` even with `max_events`. A quiet feed may never reach the count. The count is checked after each event. |
| `phux_snapshot` | Omit `scrollback` and `tail` for the viewport. `cells: true` excludes `unwrap: true` and `format`. |
| `phux_send_keys`, `phux_paste` | `timeout` requires `when_quiet`. Send at least one key. |
| `phux_share_write` | Supply `base_rev` for an update or `if_absent: true` for a new file. See [share permissions](./share.md#mcp). |

**Confirm the target first.** Killing a pane, sending `interrupt`, `terminate`
or `kill`, and approving a held action require `confirm: true`.
If delivery is uncertain, inspect the result before sending anything else.

## Array items and patterns

Check `items` for each array's element rules. For example, the states
you can list differ from those you can wait for:

```sh
phux mcp --schema | jq '.[] | select(.name == "phux_agent_list") | .inputSchema.properties.states'
phux mcp --schema | jq '.[] | select(.name == "phux_agent_wait") | .inputSchema.properties.until'
```

Use absolute paths for claims and mail conversation records. Keep the
[mail operation ID](./agent-reference.md#mail-and-path-claims) separate from the
adapter's idempotency key.

## Pane creation and execution inputs

Use the full durable session key and an `idempotency_key` for
`phux_terminal_create`. Keep both for `phux_terminal_operation`.
See [durable creation](./scripting.md#durable-terminal-creation) for recovery.
A phux 2.0 server refuses both, and `phux_execution_result`, with
`unsupported_server`. There use `phux_spawn` with an `idempotency_key` and
`phux_resource_wait`.

- `argv` defaults to `[]`. If supplied, the first argument must be nonempty.
  Use an absolute `cwd`. Environment names must be nonempty, contain no `=`,
  and cannot be `TERM` or start with `PHUX_`. No input string may contain NUL.
- `placement` defaults to a new tab. For `beside`, copy `entry`, `instance`,
  `resource` and `activation` from the observed pane. Set `axis` to
  `horizontal` for side by side or `vertical` for stacked. `ratio` is the
  fraction the original pane keeps, strictly between 0 and 1.
- For `phux_execution_result`, use the recorded `authority`, `resource`,
  `activation` and `instance`. A pane number alone cannot identify a run.

## Plugin action target

Inspect the target fields before invoking an action. The schema allows
omitted fields and rejects unknown keys.

```sh
phux mcp --schema | jq '.[] | select(.name == "phux_plugin_action") | .inputSchema.properties.action_target'
```

## Document and app results

`phux_app_open` returns a `pane` for `phux_app_close`. A slow producer
may publish later. Use `phux_documents` to check again. With `satellite`,
the app runs on that machine and `pane` is `HOST/@N`, as for a
[macOS lease](./macos-leases.md).

```text
phux_documents
  ├─ accessibility_tree → phux_tree_snapshot or phux_tree_wait
  ├─ pixel_surface      → phux_surface_snapshot
  └─ document           → inspect its kind and available methods
```

Before publication, a tree has `seq: 0` and `document: null`. A wait
returns the tree only for `matched`; `closed` and `timed_out` are normal
outcomes. PNG and JPEG frames arrive as separate image content.
See [document and page fields](./json-results.md#document-and-page-results).

## Git results

`phux_git` reads the checkout on the pane's host. `diff` needs `path`
and defaults to `area: "unstaged"`. `log` accepts a path filter. `show`
needs `sha` (4–64 hex digits).

The [CLI result](./workspace-results.md#projects-and-repositories) and foreground tool result contain
`schema_version: 1`, `terminal_id` (selector string) and `answer`.
For `show`, read `commit`; for `pr`, read `pull_request`.

| `answer.kind` or nested row | Fields (`?` permits null) |
| --- | --- |
| `status` | `root`, `branch?`, `head?`, `upstream?`, `ahead`, `behind`, `entries[]`, `truncated`, `total?` |
| `branches` | `current?`, `branches[]`, `truncated`, `total?` |
| `diff` | `path`, `area`, `text`, `truncated`, `binary` |
| `log` | `commits[]`, `has_more` |
| `commit` | `commit`, `message`, `files[]`, `diff`, `truncated` |
| `pull_request` | `number`, `title`, `state`, `url`, `head_ref`, `base_ref`, `is_draft`, `review_decision?`, `checks[]` |
| `refused` | `code`, `message` |
| `entries[]` | `path`, `from?`, `area`, `code`, `added?`, `deleted?`, `binary` |
| `branches[]` | `name`, `remote`, `current`, `upstream?`, `ahead?`, `behind?`, `sha`, `time`, `subject` |
| `commits[]`, `commit` | `sha`, `short_sha`, `subject`, `author_name`, `author_email`, `time` (Unix seconds), `refs[]` |
| `files[]` | `path`, `from?`, `added?`, `deleted?`, `binary` |
| `checks[]` | `name`, `workflow?`, `state`, `url?` |

For `refused`, read `answer.code` and `answer.message`. The CLI prints
the JSON on stdout and exits 1. MCP returns it as tool error text.
Contract 1 reports `git_unavailable` as `git_failed`.
