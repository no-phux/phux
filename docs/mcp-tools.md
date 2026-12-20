---
group: automate
order: 4
nav: MCP tools
---

# MCP tools

`[]` means an array and `?` permits JSON null. `+` adds `background: boolean`
and `idempotency_key: string`. The key is always required for
`phux_terminal_create`. `selector` means supply exactly one of `target`
and `resource_id`, both strings. For `phux_share_write`, supply either
`base_rev` or `if_absent: true`.
`phux_signal` requires `confirm: true` for `interrupt`, `terminate` and
`kill`. Use the [installed schema](./agents.md#mcp) for patterns, bounds,
alternatives and defaults.

| Tool | Required | Other parameters |
| --- | --- | --- |
| `phux_agent_answer` | `selector`, `id: string` | `+`, `choice: integer`, `text: string`, `allow_unlisted: boolean`, `socket: string` |
| `phux_agent_clear` | — | `+`, `target: string`, `socket: string`, `resource_id: string` |
| `phux_agent_emit` | `selector`, `type: string` | `+`, `data: object`, `socket: string` |
| `phux_agent_explain` | — | `target: string`, `socket: string`, `resource_id: string` |
| `phux_agent_list` | — | `socket: string`, `states: string[]`, `query: string` |
| `phux_agent_log` | `selector` | `+`, `tail: number`, `socket: string` |
| `phux_agent_prompt` | `selector`, `text: string` | `+`, `expect_agent: string`, `expect_kind: string`, `until: string[]`, `timeout_secs: integer`, `socket: string` |
| `phux_agent_questions` | `target: string` | `socket: string` |
| `phux_agent_send_keys` | `selector`, `keys: string[]` | `+`, `expect_agent: string`, `expect_kind: string`, `socket: string` |
| `phux_agent_session_close` | `selector` | `+`, `socket: string` |
| `phux_agent_session_open` | `selector`, `provider: string` | `+`, `native_id: string`, `socket: string` |
| `phux_agent_set` | `name: string` | `+`, `target: string`, `kind: string`, `state: string`, `attention: string`, `session: string`, `socket: string`, `resource_id: string` |
| `phux_agent_show` | — | `target: string`, `socket: string`, `resource_id: string` |
| `phux_agent_start` | `selector`, `name: string`, `kind: string` | `+`, `integration: string`, `timeout_secs: integer`, `force: boolean`, `args: string[]`, `socket: string` |
| `phux_agent_wait` | — | `target: string`, `any: boolean`, `until: string[]`, `timeout_secs: integer`, `socket: string`, `resource_id: string` |
| `phux_api_describe` | — | `socket: string` |
| `phux_app_close` | `pane: string`, `confirm: true` | `+`, `socket: string` |
| `phux_app_open` | `name: string` | `+`, `browser: boolean`, `url: string`, `headless: boolean`, `target: string`, `socket: string`, `resource_id: string` |
| `phux_approvals` | — | `socket: string` |
| `phux_approve` | `id: string`, `decision: string` | `+`, `confirm: boolean`, `socket: string` |
| `phux_archive` | `action: string` | `+`, `archive: string`, `socket: string` |
| `phux_ask` | `selector`, `id: string`, `question: string` | `+`, `suggestions: string[]`, `elapsed_seconds: number`, `socket: string` |
| `phux_claim_list` | — | `path: string`, `holder: string` |
| `phux_claim_release` | `fence: integer` | `+`, `as: string` |
| `phux_claim_renew` | `fence: integer` | `+`, `ttl_secs: integer`, `as: string` |
| `phux_claim_take` | `paths: string[]` | `+`, `shared: boolean`, `ttl_secs: integer`, `note: string`, `as: string` |
| `phux_click_element` | `selector` | `+`, `node: string`, `name: string`, `role: string`, `pixel: boolean`, `socket: string` |
| `phux_detach` | `confirm: true` | `+`, `session: string`, `socket: string` |
| `phux_doctor` | — | `socket: string` |
| `phux_document_click` | `selector`, `x: integer`, `y: integer` | `+`, `socket: string` |
| `phux_document_key` | `selector`, `key: string` | `+`, `socket: string` |
| `phux_document_navigate` | `selector`, `url: string` | `+`, `socket: string` |
| `phux_document_scroll` | `selector`, `dx: integer`, `dy: integer` | `+`, `socket: string` |
| `phux_document_type` | `selector`, `text: string` | `+`, `socket: string` |
| `phux_documents` | — | `socket: string` |
| `phux_execution_result` | `execution: ExecutionRef` | `timeout_secs: integer?`, `socket: string` |
| `phux_git` | `selector`, `op: string` | `+`, `path: string`, `area: string`, `skip: integer`, `limit: integer`, `sha: string`, `socket: string` |
| `phux_insert_pane` | `selector`, `new_pane: string` | `+`, `direction: string`, `ratio: number`, `socket: string` |
| `phux_kill` | `selector`, `confirm: true` | `+`, `socket: string` |
| `phux_launch` | — | `+`, `integration: string`, `list: boolean`, `target: string`, `split: string`, `ratio: number`, `cwd: string`, `extra: string[]`, `socket: string`, `resource_id: string` |
| `phux_ls` | — | `process: boolean`, `socket: string` |
| `phux_mail_ack` | `id: string` | `+`, `as: string`, `conversation_record: string` |
| `phux_mail_read` | — | `+`, `thread: string`, `all: boolean`, `peek: boolean`, `as: string`, `conversation_record: string` |
| `phux_mail_send` | `to: string[]`, `thread: string`, `message: string` | `+`, `operation_id: string`, `as: string`, `conversation_record: string` |
| `phux_move_pane` | `selector`, `source: string` | `+`, `direction: string`, `ratio: number`, `socket: string` |
| `phux_new` | `name: string` | `+`, `lifetime: string`, `command: string[]`, `cwd: string`, `socket: string` |
| `phux_operation_status` | `idempotency_key: string` | — |
| `phux_organize` | — | `+`, `session: string`, `apply: boolean`, `offline: boolean`, `min_confidence: number`, `socket: string` |
| `phux_paste` | `selector`, `text: string` | `+`, `untrusted: boolean`, `submit: boolean`, `when_quiet: number`, `timeout: number`, `socket: string` |
| `phux_perf` | — | `socket: string` |
| `phux_perf_trace` | — | `+`, `seconds: number`, `socket: string` |
| `phux_plugin_action` | `plugin_id: string`, `action_id: string` | `+`, `timeout_secs: integer`, `action_target: object`, `input: any` |
| `phux_plugin_profile` | — | `plugin_id: string`, `profile_id: string`, `config: string` |
| `phux_project_inspect` | — | `path: string` |
| `phux_relaunch` | `selector` | `+`, `socket: string` |
| `phux_rename` | `session: string`, `new_name: string` | `+`, `socket: string` |
| `phux_resource_methods` | `selector` | `socket: string` |
| `phux_resource_show` | `selector` | `socket: string` |
| `phux_resource_wait` | `selector`, `timeout_secs: integer` | `after: string`, `socket: string` |
| `phux_rm` | `selector`, `confirm: true` | `+`, `socket: string` |
| `phux_run` | `selector`, `command: string` | `+`, `timeout_secs: integer`, `force: boolean`, `socket: string` |
| `phux_send_keys` | `selector`, `keys: string[]` | `+`, `when_quiet: number`, `timeout: number`, `socket: string` |
| `phux_share_changes` | `name: string` | `since_seq: integer`, `socket: string` |
| `phux_share_edit` | `name: string`, `path: string`, `base_rev: integer`, `old: string`, `new: string` | `+`, `socket: string` |
| `phux_share_grep` | `name: string`, `pattern: string` | `path: string`, `socket: string` |
| `phux_share_ls` | `name: string` | `prefix: string`, `socket: string` |
| `phux_share_read` | `name: string`, `path: string` | `offset: integer`, `max_bytes: integer`, `line: integer`, `max_lines: integer`, `socket: string` |
| `phux_share_rm` | `name: string`, `path: string` | `+`, `socket: string` |
| `phux_share_write` | `name: string`, `path: string`, `text: string` | `+`, `base_rev: integer`, `if_absent: boolean`, `socket: string` |
| `phux_signal` | `selector`, `signal: string` | `+`, `confirm: boolean`, `socket: string` |
| `phux_snapshot` | — | `target: string`, `scrollback: number`, `cells: boolean`, `format: string`, `tail: number`, `unwrap: boolean`, `socket: string`, `resource_id: string` |
| `phux_spawn` | — | `+`, `target: string`, `satellite: string`, `split: string`, `ratio: number`, `cwd: string`, `command: string[]`, `retain_secs: integer`, `socket: string`, `resource_id: string` |
| `phux_status` | — | `socket: string` |
| `phux_surface_snapshot` | `selector` | `+`, `socket: string` |
| `phux_swap_pane` | `first: string`, `second: string` | `+`, `socket: string` |
| `phux_tag` | `selector`, `action: string` | `+`, `tags: string[]`, `socket: string` |
| `phux_terminal_create` | `session: string` | `+`, `argv: string[]`, `cwd: string?`, `env: object`, `name: string?`, `placement: TerminalPlacement`, `socket: string` |
| `phux_terminal_operation` | `idempotency_key: string`, `session: string` | `socket: string` |
| `phux_tree_snapshot` | `selector` | `+`, `socket: string` |
| `phux_tree_wait` | `selector`, `until: string` | `+`, `timeout_secs: integer`, `socket: string` |
| `phux_upload` | `selector`, `path: string` | `+`, `extension: string`, `timeout_secs: integer`, `socket: string` |
| `phux_wait` | — | `target: string`, `until: string`, `idle_ms: number`, `timeout_secs: number`, `socket: string`, `resource_id: string` |
| `phux_watch` | — | `target: string`, `max_events: number`, `timeout_secs: number`, `socket: string`, `resource_id: string` |
| `phux_whoami` | — | `socket: string` |
