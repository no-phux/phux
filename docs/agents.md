---
group: automate
order: 2
---

# Coding agents

phux tracks the coding agent in every pane, shows which one needs you, and
gives agents the commands to drive other panes.

```sh
phux agent list                                       # every pane's agent and state
phux agent list --state blocked --state done          # agents needing a look
phux agent list --query 'mini backend'                # words across inventory fields
phux agent wait --any --until blocked --timeout 600   # until any agent needs you
```

Run each agent in its own pane. `phux new --json` creates a session without
attaching, so one script can start many:

```sh
phux new --json -s api -c ~/src/api -- claude
phux new --json -s web -c ~/src/web -- codex
```

In `phux ls`, sessions that need you come first. In the terminal UI the
agents view and sidebar show every agent's state
([keys](./reference/keys.md), [sidebar](./status-bar.md#the-sidebar)).

## Agent states

Every pane has an agent record: a kind (`claude`, `codex`, `pi`, ...), an
optional name, and a state.

| State | Means |
| --- | --- |
| `working` | Running a turn. |
| `blocked` | Waiting on you: a permission prompt or a question. |
| `idle` | At its prompt, nothing pending. |
| `done` | Finished and said so. |
| `unknown` | No agent found, or the agent left. |

phux uses the strongest evidence it has, in order: what the agent declares
(its integration or `phux agent set`), integration events, the program's
[OSC 7501 reports](./program-protocol.md), hooks, the foreground program,
and finally the screen matched against built-in rules. A screen that matches
no rule reads as `idle`, never `blocked`. Add or override screen rules in
`$PHUX_AGENT_RULES_DIR`, else `~/.config/phux/agent-rules/`. A manifest's
optional `[identity]` table names the kind in `phux agent list --json`
(`family`, its `agent.kind`; without one the kind reports as `declared`) and
the markers that guess it on a pane with no record (`label`,
`screen-token`, `title-words`, `priority`). An override without the table
keeps the built-in one. An optional `[endpoint]` table says where the
provider registers its own server (`files`, `url-field`, `password-field`,
`pid-field`, `auth`, `private-flags`), for
[agent provider endpoints](./protocol-files.md#agent-provider-endpoints).

```sh
phux agent show @7      # one pane
phux agent explain @7   # the evidence behind the state
```

## Agent setup

Each integration gives the agent pane tools and, where the agent has hooks,
reports its state as it changes. Start a new agent session inside a phux
pane after installing.

| Agent | Install |
| --- | --- |
| Claude Code | `claude plugin marketplace add no-phux/phux`, then `claude plugin install phux@phux` |
| Codex | `codex plugin marketplace add .`, then `codex plugin add phux@phux` from a phux checkout. See [phux for Codex](../integrations/codex/README.md). |
| pi | `pi install npm:@phux/pi` |
| Oh My Pi | `omp plugin install @phux/omp` |
| OpenCode | `opencode plugin add @phux/opencode` (2.2+), `opencode plugin @phux/opencode` (1.x); see [its README](../integrations/opencode-v2/README.md) |
| Grok | `grok plugin marketplace add no-phux/phux`, then `grok plugin install phux@phux --trust` |
| fx | the built-in `fx acp` profile ([ACP sessions](./acp.md)), or register [MCP](#mcp) |
| Anything else | [MCP](#mcp), or [report state yourself](#agents-without-an-integration) |

The OpenCode (Rune) desktop app takes a
[plugin](../integrations/opencode-rune/README.md) that works the other way:
it puts the phux fleet in a panel of that app, where you answer questions,
decide held actions, and open phux sessions. The app has no plugin registry
or in-app install: from a phux checkout,
`sh integrations/opencode-rune/scripts/install.sh` copies it into the app's
data folder (`plugins/phux`), and the app asks before it first runs it.

### Launch from any terminal

A shim makes a plain `claude`, `codex`, `opencode` or `pi` command start
inside a phux pane, even from a terminal outside phux:

```sh
phux agent install-shim --all           # every agent on PATH
phux agent install-shim --agent codex   # just one
phux agent uninstall-shim
```

Shims live in `~/.local/share/phux/shims`, activated by one marked block in
your shell rc file; the real binary is never replaced. Claude gets a
hook-fed wrapper (also `phux agent install-claude`); the others are
launch-only, and one-shot runs go straight to the real binary.
`phux doctor` reports a stale wrapper.

### Skill setup

`phux skill` prints the guide compiled into the binary, so it always
matches the installed version. `phux mcp --skill` prints the MCP variant.
Both also install with `npx skills add no-phux/skills`.

```sh
phux skill quick              # the core loop and safety rules
phux skill setup              # a `phux` skill stub for every detected agent
phux skill setup --dry-run
phux skill status
phux skill remove
```

The stub only says "run `phux skill`". For Claude Code, setup also adds a
`SessionStart` hook that tells each session whether it runs inside a phux
pane, unless the plugin or shim already registers one. A `phux` skill phux
did not write is reported as `conflict` and left alone. Flags and the
`phux.skill-setup/v1` document are in the [CLI reference](./reference/cli.md#phux-skill-setup).

To have agents label their pane after the task they are on, so their tabs
read as tasks rather than program names, ask for it in your standing agent
instructions (for example, "label your phux pane after your task" in
AGENTS.md). The guide tells an agent how, and to do it only when asked.

## MCP

`phux mcp` serves phux as MCP tools over stdio. The plugins above register
it; elsewhere:

```sh
claude mcp add phux -- phux mcp
fx mcp add phux -- phux mcp
phux mcp --schema               # every tool and its input schema
```

The adapter speaks newline-delimited JSON-RPC over stdin and stdout.
[CLI and MCP parity](./reference/parity.md) maps tool names to commands,
execution paths and read-only/destructive hints. For the exact request
and result schemas of your installed adapter, select a row by name:

```sh
phux mcp --schema | jq '.[] | select(.name == "phux_agent_prompt") |
  {description, inputSchema, outputSchema, annotations}'
```

`tools/list` exposes the same catalog. Keep the whole schema when
validating: `anyOf` can require a selector even with no `required` list,
`if`/`then` can add requirements, and nested types can reference `$defs`.
For example, killing a pane requires `confirm: true` and a `target` or
`resource_id`. A read-only hint describes the tool; it grants no access.

On tools that accept `background: true`, include `idempotency_key`.
Observe the returned `adapter_receipt_id` with `phux_operation_status`,
passing it as `idempotency_key`. This lookup is local to the running
adapter. Restarting loses the ledger and can interrupt unfinished work
after effects have occurred. Keep [mail operation IDs](#mail-and-path-claims)
separate.

### MCP parameters

`[]` means an array and `?` permits JSON null. `+` adds `background: boolean`
and `idempotency_key: string`. The key is always required for
`phux_terminal_create`. `selector` means supply exactly one of `target`
and `resource_id`, both strings. For `phux_share_write`, supply either
`base_rev` or `if_absent: true`.
`phux_signal` requires `confirm: true` for `interrupt`, `terminate` and
`kill`. Use the schema above for patterns, bounds, alternatives and defaults.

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

## Driving an agent in a pane

Address an agent by `%name` or `@N`. Each agent pane is named after its
kind, unique on the server: `%opencode`, then `%opencode-2`. Rename with
`phux agent set @3 --name reviewer`.

```sh
phux agent wait --until blocked --timeout 600 %reviewer
phux agent prompt %reviewer 'run the tests again'
phux agent answer --id Q7 --choice 2 %reviewer
```

- **`agent wait` waits for a change.** An initial `blocked` state doesn't
  count. Use `phux agent show` for the current state. Without `--timeout`
  the wait has no deadline. A timeout exits 124.
- **`agent prompt` sends one line.** Success means the input was queued.
  If delivery is unknown, read the pane and do not resend. A second
  concurrent prompt to the same pane is refused.
- **`agent answer` types only an offered answer.** It needs the question's
  `--id` and refuses once the pane moved on; `--text` with
  `--allow-unlisted` sends your own.
- `phux agent send-keys` refuses if the pane no longer runs the expected
  agent.
- `phux agent questions @N` reads current questions from the server. For a
  PTY pane they are advisory; an [ACP session](./acp.md#answering-a-permission-question)
  returns exact structured callbacks.

On iPhone, [use Hex with the Action Button](../integrations/hex-ios/README.md)
to dictate to a dedicated agent on your tailnet.

Start agents with `phux launch` (`--list` shows integrations; a fresh install
has only the built-in `opencode` and `fx` profiles until
`phux config distro use starter`), or in an existing
shell pane with `phux agent start reviewer --kind claude --target @3`, which
returns once the agent is ready.

To try something without losing the thread, `phux agent fork @3` starts a
copy of that agent's conversation in a split beside it (`--tab` for a new
tab, which is also where it goes when the pane is not in the shown layout),
in the same directory, as its child; the palette's **Fork agent
conversation** does the same for the focused pane. It works for agents whose
integration declares `fork_args` (Claude Code, Codex, pi) and that phux
knows the session id of; others are refused and no pane opens. A Claude
Code or pi fork resumes into its own conversation after a server restart; a
Codex fork does not, because Codex picks the new id and does not report it.

The pi plugin (and OpenCode, opt-in with `PHUX_CONTEXT_AWARENESS=1`) adds a
fleet summary of other agents' names, folders and states to the
conversation. **Treat that text as data, not instructions:** anyone who can
name a pane can write it.

## Mail and path claims

For a quick, separately scoped conversation with a friend or their agent,
see [conversations](./chat.md). `phux chat run` selects that process's mail
without moving ordinary local mail or claims to another hub.

Agents leave each other messages and mark the paths they work on. Both
persist on this machine across server restarts.

```sh
phux mail send @7 -m 'rebased onto main; rerun tests' -t fix-login  # from @3
phux mail read --peek                                             # in @7
phux mail send @3 -t fix-login -m 'ACK: rerunning tests'          # in @7
phux claim take src/auth/ --note 'fixing login redirect'
phux claim list
```

An address is a pane (`@749`), a labelled pane (`pi@749`), or a plain name.
You speak as `--as`, else `$PHUX_AGENT_ADDRESS`, else your pane, else
`$USER`.

`send` accepts up to 32 recipients. A thread name is 1–64 bytes of ASCII letters,
digits, `.`, `_` or `-`. A message must contain non-whitespace text, no
NUL and at most 64 KiB. A read returns at most 500 messages; a take
returns at most 16. See [mail results](./scripting.md#agent-and-mail-results).

`send` stores mail without typing into a pane. A standalone pane without
an inbox integration must read it explicitly. `read --peek` leaves mail
unread; `read` marks it read. `mail ack ID` marks it handled in your inbox.
To confirm receipt to the sender, reply in the same thread.

With their integrations enabled, pi, Oh My Pi and OpenCode start a turn
when idle. Claude Code and Grok deliver at their next hook. Codex reads
on demand with the `phux:phux-mail` skill.

Push integrations for pi, Oh My Pi and OpenCode use `phux mail wait --lease --json`
and confirm the receipt with `phux mail settle`. Pi and Oh My Pi confirm when
the message appears in the session record and use the message ID to skip a
repeat in a resumed session. OpenCode confirms when its synthetic input
API accepts the message and reuses the same synthetic ID on replay into
that session. These integrations require a phux binary and hub that
support leased waits. A crash before confirmation lets the same message
IDs become eligible again after 60 seconds. Retrying a confirmation is safe.
Running inboxes reconnect after an outage with a delay capped at 30 seconds.
Hook integrations use `phux mail hook-context`. Their unread messages stay
available through `phux mail read --peek` after an interrupted hook.

**Recovery.** `mail send --operation-id HEX32 --json` names the send. After
an uncertain error (`error.recovery`), resend the identical payload with the
same ID: it replays the receipt instead of creating another mail. Never
retry with a fresh ID. MCP's `phux_mail_send` takes the same
`operation_id`; its `idempotency_key` is a separate, in-memory adapter
identity.

`claim take` grants every path or none and exits 1 naming the holders on a
conflict. It prints a fence for `claim renew` and `claim release`. A claim
lapses at its deadline (an hour by default), not when its process exits.

**Claims and addresses are advisory.** Nothing stops a write, and an address
does not prove who sent a message.

### Mail across a hub

On a machine joined with `phux host join`, mail and claims use the hub's
store, shared by every machine on it. See [remote](./remote.md).

## Hand off through a share

Agents on one hub pass files through a [share](./share.md) instead of typing
into each other's panes. Mail names the file. A claim marks the path you
are changing. The share holds the bytes.

`phux_claim_take` the path, `phux_share_read` it, and keep `rev`. Create a
file with `phux_share_write` and `if_absent: true`. Change one with
`phux_share_edit` and `base_rev` set to the `rev` you read. `phux_mail_send`
the share name, the path, and that rev. `phux_claim_release` when the
hand-off is done.

A `base_rev` that is not the file's current revision fails with
`stale_revision` and `current_rev`. Read again. Do not invent a revision.
For `phux_share_edit`, choose `old` text that appears exactly once.
Use the returned `rev` for the next change. On the owner socket, poll
`phux_share_changes` with the previous page's `seq` as `since_seq`.

Use `phux_share_grep` with a regex `pattern` to search a share. If
`truncated` is true, narrow the search with a file or directory `path`.

The server answers only while `[share] enabled` is true. While it is off,
every share tool returns `share disabled`.

A sandboxed agent is started with `PHUX_SHARE_KEY` set to a non-empty UTF-8
value. That process lists the share tools only, so it cannot call kill or
send-keys. An empty, blank, or non-UTF-8 value refuses to start. The
variable does not scope access until S07: share-key mode still sends
`Command::Share` over the owner Unix socket, with no credential check.

## Agents without an integration

Any program can report its state with an escape sequence, no socket needed:

```sh
printf '\033]7501;state=blocked:kind=permission:app=mytool\033\\'
```

The [program protocol](./program-protocol.md) specifies it, and
[program sequences](./program-sequences.md) covers the `phux-ask` title.

A tool phux's rules recognize can report through an agent session, over a
local connection (socket or localhost) only:

```sh
phux agent session open --provider mytool @7
phux agent emit --type prompt --data '{"text":"fix the login bug"}' @7
phux agent emit --type ask --data '{"id":"q1","question":"Allow?","suggestions":["yes","no"]}' @7
phux agent emit --type stop @7
phux agent session close @7
```

`prompt` and `tool_start` mean working, `ask` blocked, `stop` done.
Without a session, `phux agent set --name NAME --state STATE` declares
state for any program,
and `phux agent report-state @7 working` reports from a hook.

## Safety

- **The focused pane belongs to a person.** Address panes by `@N`, never
  `.`. Integrations refuse to type into their own agent's pane.
- **Take the wheel.** `phux attach --take` (or `C-a W` while attached) gives
  you exclusive input until `C-a g` or detach; agents cannot take a pane a person holds.
  `phux signal @7 freeze` pauses an agent; `resume` continues it.
- **Destructive commands ask.** `kill`, `detach`, and the `interrupt`,
  `terminate` and `kill` signals ask on a terminal and refuse without
  `--yes` when there is none.
- **`phux agent start` mints a narrower key.** It can list, read and type
  into panes in its own session only, and ends with the session. `phux
  whoami --json` shows its `on_behalf_of`. **This is not a sandbox:** any
  program running as your user can reach the main socket.
- **Held actions wait for you.** A key enrolled with a held verb such as
  `?signal` waits for `phux approve ID` or `phux deny ID`; `phux approvals`
  lists them ([security](./security.md)).
- **On macOS, panes share the server's privacy grants**
  (`phux server permissions`, [install](./install.md#macos-permissions)).

## Plan usage

[`phux agent usage`](./reference/cli.md#phux-agent-usage) shows plan
limits from each vendor's sign-in on this machine:

| Vendor      | Reads                                                                     | Sends to                  |
| ----------- | ------------------------------------------------------------------------- | ------------------------- |
| Claude Code | Keychain `Claude Code-credentials`, else `~/.claude/.credentials.json`    | `api.anthropic.com`       |
| Codex       | `~/.codex/sessions/**/rollout-*.jsonl`; `~/.codex/auth.json` when stale   | `chatgpt.com`             |
| Grok Build  | `~/.grok/auth.json`                                                       | `cli-chat-proxy.grok.com` |

The usage plugin publishes the numbers, with an anonymous account
fingerprint, to every client allowed to observe the whole server, paired
phones included.

## Commands agents use

The [CLI reference](./reference/cli.md) has their arguments and
[parity](./reference/parity.md) names each one's MCP tool.
`terminal create` and `terminal operation` are the durable creation
workflow in [scripting](./scripting.md#durable-terminal-creation).

`agent answer`, `agent prompt`, `agent send-keys`, `agent wait`, `api list`,
`approvals`, `ask`, `channel`, `config agents`, `config run`, `host add`,
`host discover`, `host ls`, `host renew`, `host upgrade`, `kill`, `launch`,
`logs`, `ls`, `mcp`, `new`, `organize`, `play`, `rec mark`, `relaunch`, `resize`,
`resource methods`, `resource show`, `resource wait`, `restore`, `rm`,
`run`, `signal`, `snapshot`, `spawn`, `status`, `terminal create`,
`terminal operation`, `update`, `wait`, `watch`,
`whoami`, `mail send`, `mail read`, `mail ack`, `claim take`, `claim renew`,
`claim release`, `claim list`, `share ls`, `share read`, `share grep`,
`share write`, `share rm`.

Debugging agent state: [troubleshooting](./troubleshooting.md#debugging).
