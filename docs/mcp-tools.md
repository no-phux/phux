---
group: automate
order: 4
nav: MCP tools
---

# MCP tools

Read these limits as input schema constraints. A tool can check more
when it runs. See the [installed schema](./agents.md#mcp) for your build.
`[]` means an array, `?` permits null. Ranges include both ends except
at a parenthesis: `(0, 1)` excludes both ends; `(0, 60]` includes 60.

See [MCP pane results](./compatibility.md#mcp-pane-results) for foreground output fields and versions.

- `socket` alone means `socket: string 1–4096 chars`. `socket: string` has no schema length limit.
- `+` adds `background: boolean` and `idempotency_key: string`. Use a
  nonzero key of 32 hex digits. It is required for `background: true`
  and for every `phux_terminal_create`. A background call returns a
  receipt. Check `phux_operation_status` in the same adapter process.
- `selector` requires exactly one string: `target` or `resource_id`.
  Where both appear as optional fields, supply at most one.
  `resource_id` matches `^(.+/)?@[0-9]+$` (2–4096 characters).
  Within `selector`, `target` takes 1–4096 characters except where
  the schema leaves its length open: `phux_send_keys`, `phux_upload`,
  `phux_paste`, `phux_kill` and `phux_ask`.
- `phux_agent_answer` requires exactly one of `choice` or `text`.
  With no suggestions, use `text` alone. With suggestions, only an
  unlisted reply needs `allow_unlisted: true`, which requires `text`.
  The [CLI](./building.md#read-and-answer-asks) also limits the answer
  to 4096 UTF-8 bytes, even when it fits the schema's character limit.
- `phux_share_write` requires either `base_rev` or `if_absent: true`.
  `phux_signal` requires `confirm: true` for `interrupt`, `terminate`
  and `kill`. `phux_approve` requires it for `decision: "approve"`.

| Tool | Required | Other parameters |
| --- | --- | --- |
| `phux_agent_answer` | `selector`, `id: string 1–4096 chars` | `+`, `choice: integer ≥1`, `text: string 1–4096 chars`, `allow_unlisted: boolean`, `socket` |
| `phux_agent_clear` | — | `+`, `target: string 1–4096 chars`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_agent_emit` | `selector`, `type: string (session_start, prompt, tool_start, tool_end, notification, ask, stop, session_end, state, provider_raw)` | `+`, `data: object`, `socket` |
| `phux_agent_explain` | — | `target: string 1–4096 chars`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_agent_list` | — | `socket`, `states: string[] ≤64 items`, `query: string 1–4096 chars` |
| `phux_agent_log` | `selector` | `+`, `tail: integer 1–10000`, `socket` |
| `phux_agent_prompt` | `selector`, `text: string 1–4096 chars` | `+`, `expect_agent: string 1–4096 chars`, `expect_kind: string 1–4096 chars`, `until: string[] ≤4 items`, `timeout_secs: integer 1–3600`, `socket` |
| `phux_agent_questions` | `target: string 1–4096 chars` | `socket` |
| `phux_agent_send_keys` | `selector`, `keys: string[] 1–64 items` | `+`, `expect_agent: string 1–4096 chars`, `expect_kind: string 1–4096 chars`, `socket` |
| `phux_agent_session_close` | `selector` | `+`, `socket` |
| `phux_agent_session_open` | `selector`, `provider: string 1–4096 chars` | `+`, `native_id: string 1–4096 chars`, `socket` |
| `phux_agent_set` | `name: string 1–4096 chars` | `+`, `target: string 1–4096 chars`, `kind: string 1–4096 chars`, `state: string (unknown, idle, working, blocked, done)`, `attention: string (none, low, normal, high)`, `session: string 1–4096 chars`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_agent_show` | — | `target: string 1–4096 chars`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_agent_start` | `selector`, `name: string 1–4096 chars`, `kind: string 1–4096 chars` | `+`, `integration: string 1–4096 chars`, `timeout_secs: integer 1–3600`, `force: boolean`, `args: string[] ≤64 items`, `socket` |
| `phux_agent_wait` | — | `target: string 1–4096 chars`, `any: boolean`, `until: string[] ≤4 items`, `timeout_secs: integer 1–3600`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_api_describe` | — | `socket` |
| `phux_app_close` | `pane: string 1–4096 chars`, `confirm: true` | `+`, `socket` |
| `phux_app_open` | `name: string 1–4096 chars` | `+`, `browser: boolean`, `url: string 1–4096 chars`, `headless: boolean`, `target: string 1–4096 chars`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_approvals` | — | `socket` |
| `phux_approve` | `id: string 32 lowercase hex digits`, `decision: string (approve, deny)` | `+`, `confirm: boolean`, `socket` |
| `phux_archive` | `action: string (export, import)` | `+`, `archive: string 1–4096 chars`, `socket` |
| `phux_ask` | `selector`, `id: string`, `question: string` | `+`, `suggestions: string[]`, `elapsed_seconds: number`, `socket: string` |
| `phux_claim_list` | — | `path: string 2–4096 chars`, `holder: string 1–128 chars` |
| `phux_claim_release` | `fence: integer 1–9223372036854775807` | `+`, `as: string 1–128 chars` |
| `phux_claim_renew` | `fence: integer 1–9223372036854775807` | `+`, `ttl_secs: integer 1–86400`, `as: string 1–128 chars` |
| `phux_claim_take` | `paths: string[] ≤64 items` | `+`, `shared: boolean`, `ttl_secs: integer 1–86400`, `note: string ≤512 chars`, `as: string 1–128 chars` |
| `phux_click_element` | `selector` | `+`, `node: string 1–8192 chars`, `name: string 1–8192 chars`, `role: string 1–8192 chars`, `pixel: boolean`, `socket` |
| `phux_detach` | `confirm: true` | `+`, `session: string 1–4096 chars`, `socket: string` |
| `phux_doctor` | — | `socket` |
| `phux_document_click` | `selector`, `x: integer 0–4294967295`, `y: integer 0–4294967295` | `+`, `socket` |
| `phux_document_key` | `selector`, `key: string (Enter, Tab, Backspace, Escape, ArrowUp, ArrowDown, ArrowLeft, ArrowRight)` | `+`, `socket` |
| `phux_document_navigate` | `selector`, `url: string 1–8192 chars` | `+`, `socket` |
| `phux_document_scroll` | `selector`, `dx: integer -2147483648–2147483647`, `dy: integer -2147483648–2147483647` | `+`, `socket` |
| `phux_document_type` | `selector`, `text: string 1–8192 chars` | `+`, `socket` |
| `phux_documents` | — | `socket` |
| `phux_execution_result` | `execution: ExecutionRef` | `timeout_secs: integer? 1–3600`, `socket` |
| `phux_git` | `selector`, `op: string (status, diff, log, branches, pr, show)` | `+`, `path: string 1–4096 chars`, `area: string (unstaged, staged, untracked)`, `skip: integer ≥0`, `limit: integer 1–100`, `sha: string 1–4096 chars`, `socket` |
| `phux_insert_pane` | `selector`, `new_pane: string 1–4096 chars` | `+`, `direction: string (horizontal, vertical)`, `ratio: number (0, 1)`, `socket` |
| `phux_kill` | `selector`, `confirm: true` | `+`, `socket: string` |
| `phux_launch` | — | `+`, `integration: string 1–4096 chars`, `list: boolean`, `target: string 1–4096 chars`, `split: string (horizontal, vertical)`, `ratio: number (0, 1)`, `cwd: string 1–4096 chars`, `extra: string[] ≤64 items`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_ls` | — | `process: boolean`, `socket: string` |
| `phux_mail_ack` | `id: string 32 lowercase hex digits` | `+`, `as: string 1–128 chars`, `conversation_record: string 2–4096 chars` |
| `phux_mail_read` | — | `+`, `thread: string 1–64 chars`, `all: boolean`, `peek: boolean`, `as: string 1–128 chars`, `conversation_record: string 2–4096 chars` |
| `phux_mail_send` | `to: string[] 1–32 items`, `thread: string 1–64 chars`, `message: string 1–65536 chars` | `+`, `operation_id: string 32 chars`, `as: string 1–128 chars`, `conversation_record: string 2–4096 chars` |
| `phux_move_pane` | `selector`, `source: string 1–4096 chars` | `+`, `direction: string (horizontal, vertical)`, `ratio: number (0, 1)`, `socket` |
| `phux_new` | `name: string 1–4096 chars` | `+`, `lifetime: string (persistent, ephemeral)`, `command: string[] ≤64 items`, `cwd: string 1–4096 chars`, `socket` |
| `phux_operation_status` | `idempotency_key: string 32 chars` | — |
| `phux_organize` | — | `+`, `session: string 1–4096 chars`, `apply: boolean`, `offline: boolean`, `min_confidence: number 0–1`, `socket` |
| `phux_paste` | `selector`, `text: string` | `+`, `untrusted: boolean`, `submit: boolean`, `when_quiet: number (0, 3600]`, `timeout: number (0, 3600]`, `socket: string` |
| `phux_perf` | — | `socket` |
| `phux_perf_trace` | — | `+`, `seconds: number (0, 60]`, `socket` |
| `phux_plugin_action` | `plugin_id: string 1–4096 chars`, `action_id: string 1–4096 chars` | `+`, `timeout_secs: integer ≥0`, `action_target: object`, `input: any` |
| `phux_plugin_profile` | — | `plugin_id: string 1–4096 chars`, `profile_id: string 1–4096 chars`, `config: string 1–4096 chars` |
| `phux_project_inspect` | — | `path: string 1–4096 chars` |
| `phux_relaunch` | `selector` | `+`, `socket` |
| `phux_rename` | `session: string 1–4096 chars`, `new_name: string 1–4096 chars` | `+`, `socket` |
| `phux_resource_methods` | `selector` | `socket` |
| `phux_resource_show` | `selector` | `socket` |
| `phux_resource_wait` | `selector`, `timeout_secs: integer 1–3600` | `after: string 3–4096 chars`, `socket` |
| `phux_rm` | `selector`, `confirm: true` | `+`, `socket` |
| `phux_run` | `selector`, `command: string 1–4096 chars` | `+`, `timeout_secs: integer 1–3600`, `force: boolean`, `socket` |
| `phux_send_keys` | `selector`, `keys: string[]` | `+`, `when_quiet: number (0, 3600]`, `timeout: number (0, 3600]`, `socket: string` |
| `phux_share_changes` | `name: string 1–64 chars` | `since_seq: integer ≥0`, `socket` |
| `phux_share_edit` | `name: string 1–64 chars`, `path: string 1–4096 chars`, `base_rev: integer ≥0`, `old: string 1–8388608 chars`, `new: string ≤8388608 chars` | `+`, `socket` |
| `phux_share_grep` | `name: string 1–64 chars`, `pattern: string 1–4096 chars` | `path: string 1–4096 chars`, `socket` |
| `phux_share_ls` | `name: string 1–64 chars` | `prefix: string ≤4096 chars`, `socket` |
| `phux_share_read` | `name: string 1–64 chars`, `path: string 1–4096 chars` | `offset: integer ≥0`, `max_bytes: integer 1–65536`, `line: integer ≥1`, `max_lines: integer ≥1`, `socket` |
| `phux_share_rm` | `name: string 1–64 chars`, `path: string 1–4096 chars` | `+`, `socket` |
| `phux_share_write` | `name: string 1–64 chars`, `path: string 1–4096 chars`, `text: string ≤8388608 chars` | `+`, `base_rev: integer ≥0`, `if_absent: boolean`, `socket` |
| `phux_signal` | `selector`, `signal: string (interrupt, freeze, resume, terminate, kill)` | `+`, `confirm: boolean`, `socket` |
| `phux_snapshot` | — | `target: string`, `scrollback: number`, `cells: boolean`, `format: string (html, vt)`, `tail: number`, `unwrap: boolean`, `socket: string`, `resource_id: string 2–4096 chars` |
| `phux_spawn` | — | `+`, `target: string 1–4096 chars`, `satellite: string 1–4096 chars`, `split: string (horizontal, vertical)`, `ratio: number (0, 1)`, `cwd: string 1–4096 chars`, `command: string[] ≤64 items`, `retain_secs: integer 0–86400`, `socket`, `resource_id: string 2–4096 chars` |
| `phux_status` | — | `socket` |
| `phux_surface_snapshot` | `selector` | `+`, `socket` |
| `phux_swap_pane` | `first: string 1–4096 chars`, `second: string 1–4096 chars` | `+`, `socket` |
| `phux_tag` | `selector`, `action: string (ls, add, rm)` | `+`, `tags: string[] ≤64 items`, `socket` |
| `phux_terminal_create` | `session: string`, `idempotency_key: string` | `background: boolean`, `argv: string[] ≤256 items`, `cwd: string?`, `env: object`, `name: string? 1–256 chars`, `placement: TerminalPlacement`, `socket: string` |
| `phux_terminal_operation` | `idempotency_key: string`, `session: string` | `socket: string` |
| `phux_tree_snapshot` | `selector` | `+`, `socket` |
| `phux_tree_wait` | `selector`, `until: string 1–4096 chars` | `+`, `timeout_secs: integer 1–3600`, `socket` |
| `phux_upload` | `selector`, `path: string ≥1 char` | `+`, `extension: string`, `timeout_secs: integer 1–3600`, `socket: string` |
| `phux_wait` | — | `target: string`, `until: string`, `idle_ms: number`, `timeout_secs: number`, `socket: string`, `resource_id: string 2–4096 chars` |
| `phux_watch` | — | `target: string`, `max_events: number`, `timeout_secs: number`, `socket: string`, `resource_id: string 2–4096 chars` |
| `phux_whoami` | — | `socket` |

## Runtime limits

For the four tools below, use unsigned integer literals for `number`
fields. The adapter ignores negative and fractional values. For example,
`timeout_secs: 0.5` can leave a wait or watch running indefinitely.

- `phux_ask`: `elapsed_seconds` counts whole seconds already spent waiting.
  Omit `suggestions` for an empty list.
- `phux_wait`: `until` takes precedence over `idle_ms` (default 500).
  `timeout_secs: 0` checks once. Omit it to wait without a deadline.
- `phux_watch`: set `timeout_secs` to bound a quiet stream. A timeout
  returns the events collected so far. The adapter checks `max_events`
  after each event, so even `0` can return one event.
- `phux_snapshot`: `scrollback` and `tail` accept 0–4294967295; larger
  values count as absent. Omit both for the viewport. `cells: true`
  rules out `unwrap: true` and `format`.

`phux_send_keys` needs at least one key. For it and `phux_paste`,
`timeout` requires `when_quiet` and defaults to 60 seconds when waiting
for quiet. Both accept fractional seconds.

Only `phux_ls`, `phux_snapshot`, `phux_send_keys`, `phux_paste`, `phux_wait`,
`phux_watch` and `phux_ask` leave extra top-level properties open in the
input schema. Stick to the listed fields: `phux_ls` and `phux_paste`
reject unknown arguments at runtime.

## Array items and patterns

- `phux_agent_list.states` accepts `unknown`, `idle`, `working`, `blocked`
  and `done`. The `until` arrays on `phux_agent_wait` and `phux_agent_prompt`
  accept the same states except `unknown`.
- Each string in `phux_launch.extra`, `phux_new.command`, `phux_spawn.command`, `phux_tag.tags`,
  `phux_agent_send_keys.keys` and `phux_agent_start.args` takes 1–4096 characters.
- Each `phux_mail_send.to` address takes 1–128 characters. Thread names
  use ASCII letters, digits, `.`, `_` and `-`. `operation_id` takes a
  nonzero 32-digit hex string.
- Mail `conversation_record`, `phux_claim_list.path` and each
  `phux_claim_take.paths` item must start with `/`. Each claim path
  in the array takes 2–4096 characters. `phux_upload.extension` takes
  1–16 ASCII letters or digits.

## Pane creation and execution inputs

For `phux_terminal_create` and `phux_terminal_operation`, `session` is
a full durable key. Durable keys match `^[a-zA-Z2-7]{25}[aAeEiImMqQuUyY4]$`
and cannot consist entirely of `a` or `A` in any combination.

For `phux_terminal_create`, `argv` defaults to `[]`. If present, the
first argument must be nonempty. `cwd` and `name` default to null;
a supplied directory must start with `/`. `env` defaults to `{}` and
accepts up to 256 string values. Names must be nonempty, contain no
`=` and cannot be `TERM` or start with `PHUX_`. No argument, directory,
name, environment key or value may contain NUL.

`TerminalPlacement` defaults to `{"type":"new_group"}` (a new tab).
For a split, pass all of these fields and no others:

| Field | Value |
| --- | --- |
| `type` | `"beside"` |
| `entry`, `instance` | 32 hex digits each, from the observed anchor |
| `resource`, `activation` | Full durable resource key and integer ≥1 |
| `axis` | `"horizontal"` (side by side) or `"vertical"` (stacked) |
| `ratio` | Fraction retained by the anchor, strictly between 0 and 1 |

For `phux_execution_result`, `timeout_secs` defaults to null.
`ExecutionRef` requires exactly `authority` and `resource` (full
durable keys), `activation` (integer ≥1) and `instance` (a nonzero
32-digit hex string). Use the recorded execution's identity.

## Plugin action target

`phux_plugin_action.action_target` accepts two nonnegative integers (`activation`,
`session_handle`) and these strings: `arrangement`, `authority`, `entry`,
`group`, `host`, `instance`, `resource`, `resource_handle`, `route`,
`satellite`, `session`, `session_name`, `transport`, `workspace`.
All fields are optional in the schema. Other keys are rejected.

## Document and app results

These foreground results have `schema_version: 1`. For the corresponding
[CLI fields](./json-results.md#document-and-page-results), use `--json`.

- `phux_documents` returns `documents[]` and `unreachable[]` (notices
  about missing hosts). Each row has `id`, `kind` (`accessibility_tree`,
  `pixel_surface`, `document`) and four nullable fields: `parent`, `name`,
  `producer` (`connected`, `gone`) and `control` (`page`, `window`, `display`).
- `phux_app_open` returns numeric `terminal_id`, `satellite` (null locally),
  `replayed`, `pane`, `documents[]` as above and optional `resource_id`.
  List again if a producer was slow. Pass `pane` to `phux_app_close`.
- `phux_tree_snapshot` returns `seq` and `document` (0 and null before
  publication). `phux_tree_wait` adds both fields only for `outcome: "matched"`.
  `closed` and `timed_out` are normal outcomes. The timeout defaults to 60 s.
- `phux_surface_snapshot` returns `seq`, `bytes`, `format`, `width`, `height`,
  `content_type` and `out` (null). PNG and JPEG frames arrive separately
  as image content. Without a recognized image, format and dimensions are null.
- `phux_document_navigate`, `phux_document_click`, `phux_document_type`,
  `phux_document_key` and `phux_document_scroll` return `sent` (document ID).
  `phux_click_element` returns the `tree click` fields, including `path`.

## Git results

`phux_git` reads the checkout on the pane's host. `diff` needs `path`
and defaults to `area: "unstaged"`. `log` accepts a path filter and defaults
to `skip: 0`, `limit: 20`. `show` needs `sha` (4–64 hex digits).

The [CLI result](./cli-results.md) and foreground tool result contain
`schema_version: 1`, `terminal_id` (selector string) and `answer`.
For `show`, read `commit`; for `pr`, read `pull_request`.

| `answer.kind` or nested row | Fields (`?` permits null) |
| --- | --- |
| `status` | `root`, `branch?`, `head?`, `upstream?`, `ahead`, `behind`, `entries[]`, `truncated`, `total?`. |
| `branches` | `current?`, `branches[]`, `truncated`, `total?`. |
| `diff` | `path`, `area`, `text`, `truncated`, `binary`. |
| `log` | `commits[]`, `has_more`. |
| `commit` | `commit`, `message`, `files[]`, `diff`, `truncated`. |
| `pull_request` | `number`, `title`, `state`, `url`, `head_ref`, `base_ref`, `is_draft`, `review_decision?`, `checks[]`. |
| `refused` | `code`, `message`. |
| `entries[]` | `path`, `from?`, `area`, `code`, `added?`, `deleted?`, `binary`. Area: `conflicted`, `staged`, `unstaged`, `untracked` or `unknown`. |
| `branches[]` | `name`, `remote`, `current`, `upstream?`, `ahead?`, `behind?`, `sha`, `time`, `subject`. |
| `commits[]`, `commit` | `sha`, `short_sha`, `subject`, `author_name`, `author_email`, `time` (Unix seconds), `refs[]`. |
| `files[]` | `path`, `from?`, `added?`, `deleted?`, `binary`. |
| `checks[]` | `name`, `workflow?`, `state`, `url?`. State: `pending`, `success`, `failure`, `neutral`, `skipped`, `cancelled` or `unknown`. |

Pull request `state` is `open`, `closed`, `merged` or `unknown`.
`review_decision` is null, `approved`, `changes_requested`, `review_required`
or `unknown`.

For `refused`, read `answer.code` and `answer.message`. The CLI prints
the JSON on stdout and exits 1. MCP returns the JSON as tool error text.
The protocol defines `cwd_unknown`, `not_a_repository`, `invalid_path`,
`not_found`, `invalid_request`, `timeout`, `busy`, `git_failed`,
`git_unavailable`, `read_failed`, `gh_unavailable`, `gh_unauthenticated`,
`no_pull_request`, `gh_failed` and `unknown`. Contract 1 reports
`git_unavailable` as `git_failed`.
