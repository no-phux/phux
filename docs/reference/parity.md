# CLI and MCP parity

Each MCP tool, the `phux` command it mirrors, and its read-only and destructive hints.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

Every tool that `phux mcp` serves, and the `phux` verb it mirrors. A tool runs the same `phux` with argv, never a shell, bounded in time and output, and returns the document that the verb prints with `--json`.

| Tool | CLI verb | Read-only | Destructive |
|---|---|---|---|
| `phux_operation_status` | none (automation only) | yes | no |
| `phux_ls` | `phux ls` | yes | no |
| `phux_snapshot` | `phux snapshot` | yes | no |
| `phux_send_keys` | `phux send-keys` | no | yes |
| `phux_upload` | `phux upload` | no | yes |
| `phux_paste` | `phux paste` | no | yes |
| `phux_run` | `phux run` | no | yes |
| `phux_wait` | `phux wait` | yes | no |
| `phux_new` | `phux new` | no | no |
| `phux_kill` | `phux kill` | no | yes |
| `phux_detach` | `phux detach` | no | yes |
| `phux_watch` | `phux watch` | yes | no |
| `phux_ask` | `phux ask` | no | no |
| `phux_launch` | `phux launch` | no | yes |
| `phux_spawn` | `phux spawn` | no | no |
| `phux_signal` | `phux signal` | no | yes |
| `phux_tag` | `phux tag` | no | no |
| `phux_rename` | `phux rename` | no | no |
| `phux_insert_pane` | `phux insert-pane` | no | no |
| `phux_move_pane` | `phux mv` | no | no |
| `phux_swap_pane` | `phux swap-pane` | no | no |
| `phux_archive` | `phux archive` | no | no |
| `phux_plugin_action` | `phux config run` | no | yes |
| `phux_plugin_profile` | none (automation only) | yes | no |
| `phux_rm` | `phux rm` | no | yes |
| `phux_relaunch` | `phux relaunch` | no | no |
| `phux_agent_list` | `phux agent list` | yes | no |
| `phux_agent_show` | `phux agent show` | yes | no |
| `phux_agent_explain` | `phux agent explain` | yes | no |
| `phux_agent_questions` | `phux agent questions` | yes | no |
| `phux_agent_set` | `phux agent set` | no | no |
| `phux_agent_clear` | `phux agent clear` | no | no |
| `phux_agent_wait` | `phux agent wait` | yes | no |
| `phux_agent_send_keys` | `phux agent send-keys` | no | yes |
| `phux_agent_prompt` | `phux agent prompt` | no | yes |
| `phux_agent_answer` | `phux agent answer` | no | yes |
| `phux_agent_start` | `phux agent start` | no | yes |
| `phux_agent_session_open` | `phux agent session open` | no | no |
| `phux_agent_session_close` | `phux agent session close` | no | yes |
| `phux_agent_emit` | `phux agent emit` | no | yes |
| `phux_agent_log` | `phux agent log` | no | no |
| `phux_status` | `phux status` | yes | no |
| `phux_doctor` | `phux doctor` | yes | no |
| `phux_whoami` | `phux whoami` | yes | no |
| `phux_mail_send` | `phux mail send` | no | no |
| `phux_mail_read` | `phux mail read` | no | no |
| `phux_mail_ack` | `phux mail ack` | no | no |
| `phux_claim_take` | `phux claim take` | no | no |
| `phux_claim_renew` | `phux claim renew` | no | no |
| `phux_claim_release` | `phux claim release` | no | no |
| `phux_claim_list` | `phux claim list` | yes | no |
| `phux_resource_show` | `phux resource show` | yes | no |
| `phux_resource_wait` | `phux resource wait` | yes | no |
| `phux_resource_methods` | `phux resource methods` | yes | no |
| `phux_show` | `phux show` | no | no |
| `phux_tree_snapshot` | `phux agent tree snapshot` | no | no |
| `phux_tree_wait` | `phux agent tree follow` | no | no |
| `phux_surface_snapshot` | `phux agent surface snapshot` | no | no |
| `phux_document_navigate` | `phux agent page navigate` | no | yes |
| `phux_document_click` | `phux agent page click` | no | yes |
| `phux_document_type` | `phux agent page type` | no | yes |
| `phux_document_key` | `phux agent page key` | no | yes |
| `phux_document_scroll` | `phux agent page scroll` | no | yes |
| `phux_click_element` | `phux agent tree click` | no | yes |
| `phux_app_open` | `phux spawn` | no | yes |
| `phux_app_close` | `phux kill` | no | yes |
| `phux_approvals` | `phux approvals` | yes | no |
| `phux_approve` | `phux approve` | no | yes |
| `phux_git` | `phux git` | no | yes |
| `phux_share_ls` | `phux share ls` | yes | no |
| `phux_share_read` | `phux share read` | yes | no |
| `phux_share_write` | `phux share write` | no | yes |
| `phux_share_edit` | `phux share edit` | no | yes |
| `phux_share_grep` | `phux share grep` | yes | no |
| `phux_share_changes` | `phux share changes` | yes | no |
| `phux_share_rm` | `phux share rm` | no | yes |

## Automation-only tools

- `phux_operation_status`: observe an adapter-scoped mutation without blocking on approval.
- `phux_plugin_profile`: lists the profiles configured plugin manifests declare; `phux plugin list` and `phux config plugins` list the manifests, not their profiles.

## CLI verbs without a tool

Agent-facing verbs that have no MCP tool yet:

- `phux host renew`: operator host-registry certificate renewal, not an agent action.
- `phux config distro list`: local distro package inventory; no server action.
- `phux config distro current`: local configured selection; no server action.
- `phux config distro use`: operator config-file selection; reload is explicitly separate.
- `phux config distro off`: operator config-file selection; reload is explicitly separate.
- `phux logs`: local operator log inventory and tailing, not a model-facing server action.
- `phux update`: replaces the operator's installed binaries; installation management stays outside MCP.
- `phux channel`: changes the operator's installed release channel; installation management stays outside MCP.
- `phux config agents`: local config inventory of declared agent integrations; `phux_agent_list` covers the live agents.
- `phux host add`: operator host-registry enrollment, not an agent action.
- `phux host ls`: operator inventory of the host registry, not an agent action.
- `phux host discover`: operator tailnet inventory for enrollment, not an agent action.
- `phux host upgrade`: operator host-registry transport upgrade, not an agent action.
- `phux pair`: mints a pairing secret; credential handling stays outside the model-facing set.
- `phux mcp`: launches this adapter itself.
- `phux on`: foreground shell subscription invokes an explicit local program; MCP does not run event handlers.
- `phux deny`: `phux_approve` decides both ways: `decision: deny` is `phux deny`.
- `phux resize`: not exposed over MCP yet; a known parity gap.
- `phux restore`: an operator's after-restart sweep; an agent relaunches the one pane it means with `phux_relaunch`.
- `phux rec`: not exposed over MCP yet; a recording is written to a file on the adapter's host.
- `phux play`: not exposed over MCP yet; playback replays a file from the adapter's host.
- `phux rec mark`: not exposed over MCP yet; it marks recordings written on the adapter's host.

## Annotation sources

The hints describe the most a tool can do. Read-only tools change nothing. Destructive tools can end a process, disconnect clients, release a held action, change files, send input or execute a program.

The adapter requires `confirm: true` where the CLI asks for `--yes`: `phux_kill`, `phux_app_close`, `phux_rm`, `phux_detach`, `phux_signal` (interrupt, terminate or kill) and `phux_approve` (approval only).
