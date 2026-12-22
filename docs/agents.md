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

## Decision Inbox

The default build leaves the inbox off. From a checkout, run the `decision`
command with the optional `decision-inbox` feature:

```sh
cargo run --locked -p phux --features decision-inbox -- decision
```

In the terminal, **Tab** cycles through **Needs you**,
**In progress** and **Closed**. Higher urgency comes first, then older
requests. **j/k** move, **Page Up/Down** scroll the card, and **/** filters
by agent, source or title. Submit an empty filter to clear it.

| Key | When offered |
| --- | --- |
| Enter | Select a choice with j/k and Enter, type an answer, visit a live pane, or expand a card. Esc returns to the list. |
| a / n | Accept the displayed primary action or deny. |
| Space | Type, paste or dictate feedback with hex or OS dictation. Enter sends; Esc cancels. |
| d / r | Defer or resolve. |
| z | Undo a reversible decision on the selected row or the last reversible receipt. |
| p | Visit the exact live local pane. Ctrl-] returns to the inbox. |
| q | Quit from the list. |

Steer moves a request to **In progress**. When the producer publishes a new
revision, it returns to **Needs you**. Undo cannot retract delivered input
or reverse a command. An observed wait may only offer a pane visit. A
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

## Agent states

Run `phux agent show @7` for the current state. `phux agent explain @7` shows
where it came from.

| State | Means |
| --- | --- |
| `working` | Running a turn. |
| `blocked` | Waiting on you: a permission prompt or a question. |
| `idle` | At its prompt, nothing pending. |
| `done` | Finished and said so. |
| `unknown` | No current state available. |

For an opt-in review queue across harnesses, see
[Decision Inbox signals and rules](../examples/lua/attention.md).

`agent prompt` and `agent wait` require a published
[agent record](./program-sequences.md#the-agent-record). A pane can appear in
`agent list` without one. If `explain` shows `no_agent_record`, check
[agent setup](#agent-setup) and start a new agent session.

The server publishes the state; `explain` shows which screen rules match.
Override or add rules in `$PHUX_AGENT_RULES_DIR`, else
`$XDG_CONFIG_HOME/phux/agent-rules` (default `~/.config/phux/agent-rules`).
Manifests may declare `[identity]` guessing markers and an `[endpoint]` that
locates the provider's own server
([agent provider endpoints](./protocol-files.md#agent-provider-endpoints)).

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
| OpenCode | `opencode plugin add @phux/opencode` (2.2+), `opencode plugin @phux/opencode` (1.x). [Open a terminal tab, verify it, or remove the plugin](./opencode.md). |
| Grok | `grok plugin marketplace add no-phux/phux`, then `grok plugin install phux@phux --trust` |
| fx | the built-in `fx acp` profile ([ACP sessions](./acp.md)), or register [MCP](#mcp) |
| Anything else | [MCP](#mcp), or [report state yourself](#agents-without-an-integration) |

Grok also loads Claude Code plugins but runs only one plugin named `phux`,
preferring its own. If you use both agents, install both plugins: with the
Claude Code plugin alone, a Grok pane reports as Claude.

The optional [OpenCode Rune fleet panel](../integrations/opencode-rune/README.md)
shows the fleet, questions, held actions and sessions in that app. From a
phux checkout, `sh integrations/opencode-rune/scripts/install.sh` installs
it into `plugins/phux`.

### Launch from any terminal

A shim makes a plain `claude`, `codex`, `opencode` or `pi` command start
inside a phux pane, even from a terminal outside phux:

```sh
phux agent install-shim --all           # every agent on PATH
phux agent install-shim --agent codex   # just one
phux agent uninstall-shim
```

Shims live in `~/.local/share/phux/shims`, activated by one marked block in
your shell rc file; the real binary is never replaced. Claude gets a hook-fed
wrapper (also `phux agent install-claude`); the others are launch-only and
one-shot runs go straight to the real binary. `phux doctor` reports a stale
wrapper.

### Skill setup

`phux skill` prints the guide compiled into the binary, so it matches the
installed version; `phux mcp --skill` prints the MCP variant. Both also
install with `npx skills add no-phux/skills`.

```sh
phux skill quick              # the core loop and safety rules
phux skill setup              # a `phux` skill stub for every detected agent
phux skill setup --dry-run
phux skill status
phux skill remove
```

The stub only says "run `phux skill`". For Claude Code and Codex, setup also
adds a `SessionStart` hook telling each session whether it runs in a phux pane
(unless Claude's plugin or shim already registers one; approve in Codex with
`/hooks`). Foreign `phux` skills report `conflict` and stay untouched
(`--force` overrides). Flags and `phux.skill-setup/v1` are in the
[CLI reference](./reference/cli.md#phux-skill-setup).

To have agents label their pane after the task they are on, ask for it in
standing agent instructions (for example, "label your phux pane after your
task" in AGENTS.md). The guide tells an agent how, and to do it only when
asked.

## MCP

`phux mcp` serves phux as MCP tools over stdio; the plugins register it.
Elsewhere:

```sh
claude mcp add phux -- phux mcp
fx mcp add phux -- phux mcp
phux mcp --schema               # every tool and its input schema
```

The adapter speaks newline-delimited JSON-RPC over stdin and stdout.
[CLI and MCP parity](./reference/parity.md) maps tools to commands, execution
paths and read-only/destructive hints. `phux mcp --schema` and `tools/list`
serve the installed catalog; select a tool's full schema by name:

```sh
phux mcp --schema | jq '.[] | select(.name == "phux_agent_prompt") |
  {description, inputSchema, outputSchema, annotations}'
```

Validate with the whole schema (`anyOf`, `if`/`then`, `$defs`). A read-only
hint grants no access.

On tools that accept `background: true`, include `idempotency_key`. Observe
the returned `adapter_receipt_id` with `phux_operation_status` (passing it as
`idempotency_key`). This ledger is local to the adapter process: restarting
loses it and can interrupt unfinished work after effects occurred. Keep
[mail operation IDs](#mail-and-path-claims) separate. Check `isError` first,
then `structuredContent` or the first `content` block's JSON text. Lookup
returns `state`: `pending` with an `approval_check` hint, `completed` with
`result`, or `failed` with `error`; an unknown key is `operation_not_found`.
The receipt's `operation_id` aliases `adapter_receipt_id`.

See [MCP tools](./mcp-tools.md) for required and optional parameters.

## Driving an agent in a pane

Address an agent by `%name` or `@N`. Each agent pane is named after its kind,
unique on the server: `%opencode`, then `%opencode-2`. Rename with
`phux agent set @3 --name reviewer`.

```sh
phux agent wait --until blocked --timeout 600 %reviewer
phux agent prompt %reviewer 'run the tests again'
phux agent answer --id Q7 --choice 2 %reviewer
```

- **`agent wait` waits for a change.** An initial `blocked` state doesn't
  count; use `phux agent show` for the current state. Without `--timeout` the
  wait has no deadline. A timeout exits 124.
- **`agent prompt` sends one line.** Success means the input was queued. If
  delivery is unknown, read the pane and do not resend. A second concurrent
  prompt to the same pane is refused.
- **`agent answer` requires the current question's `--id`.** Use `--choice`
  for a numbered suggestion or `--text` for your answer. Add
  `--allow-unlisted` only when your text falls outside a nonempty list of
  suggestions.
- `phux agent send-keys` refuses if the pane no longer runs the expected
  agent.
- `phux agent questions @N` reads current questions from the server. For a
  PTY pane they are advisory; an
  [ACP session](./acp.md#answering-a-permission-question) returns exact
  structured callbacks.

On iPhone, [use Hex with the Action Button](../integrations/hex-ios/README.md)
to dictate to a dedicated agent on your tailnet.

Start agents with `phux launch` (`--list` shows integrations; a fresh install
has only the built-in `opencode` and `fx` profiles until `phux config distro
use starter`), or in an existing shell pane with
`phux agent start reviewer --kind claude --target @3`, which returns once the
agent is ready.

`phux agent fork @3` starts a copy of that agent's conversation beside it
(`--tab` for a new tab, also used when the pane is not in the shown layout),
in the same directory and as its child; the palette's **Fork agent
conversation** does the same for the focused pane. It works for agents whose
integration declares `fork_args` (Claude Code, Codex, pi) and whose session id
phux knows; otherwise it refuses and opens nothing. Claude Code and pi forks
resume after a server restart; Codex forks do not, because Codex picks the new
id and does not report it.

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

`send` accepts up to 32 recipients. A thread name is 1–64 bytes of ASCII
letters, digits, `.`, `_` or `-`. A message must contain non-whitespace text,
no NUL and at most 64 KiB. A read returns at most 500 messages; a take
returns at most 16. See
[mail results](./json-results.md#agent-and-mail-results).

`send` stores mail without typing into a pane. A standalone pane without an
inbox integration must read it explicitly. `read --peek` leaves mail unread;
`read` marks it read. `mail ack ID` marks it handled in your inbox. To confirm
receipt to the sender, reply in the same thread.

With their integrations enabled, pi, Oh My Pi and OpenCode start a turn when
idle; Claude Code and Grok deliver at their next hook; Codex reads on demand
with the `phux:phux-mail` skill. Push integrations take mail with
`phux mail wait --lease --json` and confirm with `phux mail settle` (an
unsettled batch is retried after 60 seconds; confirmation is idempotent).
Hook integrations use `phux mail hook-context`; unread mail stays available
through `phux mail read --peek` after an interrupted hook.

**Recovery.** `mail send --operation-id HEX32 --json` names the send. After
an uncertain error (`error.recovery`), resend the identical payload with the
same ID: it replays the receipt instead of creating another mail. Never retry
with a fresh ID. MCP's `phux_mail_send` takes the same `operation_id`; its
`idempotency_key` is a separate, in-memory adapter identity.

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
into each other's panes:

1. `phux_claim_take` the path; `phux_share_read` the file and keep `rev`.
2. Create with `phux_share_write` + `if_absent: true`, or edit with
   `phux_share_edit` + `base_rev` set to `rev` (`old` must match once).
3. `phux_mail_send` the share name, path and `rev`; `phux_claim_release`
   when done.

A stale `base_rev` fails with `stale_revision` and `current_rev`. On the
owner socket, poll `phux_share_changes` with the previous page's `seq` as
`since_seq`. `phux_share_grep` takes a regex `pattern`; when `truncated`,
narrow with a file or directory `path`. Share tools require
`[share] enabled`.

**`PHUX_SHARE_KEY` filters the tool list. It does not restrict file access.**
The [share tools](./share.md#mcp) still use the owner's Unix socket.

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
Without a session, `phux agent set --name NAME --state STATE` declares state
for any program, and `phux agent report-state @7 working` reports from a hook.

## Safety

- **The focused pane belongs to a person.** Address panes by `@N`, never
  `.`. Integrations refuse to type into their own agent's pane.
- **Take the wheel.** `phux attach --take` (or `C-a W` while attached) gives
  you exclusive input until `C-a g` or detach; agents cannot take a pane a
  person holds. `phux signal @7 freeze` pauses an agent; `resume` continues it.
- **Destructive commands ask.** `kill`, `rm`, `detach`, `approve`, and the
  `interrupt`, `terminate` and `kill` signals ask on a terminal and refuse
  without `--yes` when there is none.
- **`phux agent start` mints a narrower key.** It can list, read and type
  into panes in its own session only (`INVENTORY`, `OBSERVE`, `INPUT`,
  `BIND`), and ends on expiry (12 hours by default), session deletion,
  withdrawal, or server restart. `phux whoami --json` shows its
  `on_behalf_of`. **This is not a sandbox:** any program running as your user
  can reach the main socket.
- **Held actions wait for you.** A key enrolled with a held verb such as
  `?signal` waits for `phux approve ID` or `phux deny ID`; `phux approvals`
  lists them ([security](./security.md)).
- **On macOS, panes share the server's privacy grants**
  (`phux server permissions`, [install](./install.md#macos-permissions)).

## Approval records

`phux approvals --json` returns `schema_version: 1` and `approvals[]`, oldest
first. An action decided during the scan can disappear from the list.

| Field | Meaning |
| --- | --- |
| `id` | 32 lowercase hex digits. Pass this string to `approve` or `deny`. |
| `requester` | `client` (numeric connection ID), optional `credential_id` and optional untrusted `client_name` |
| `method`, `subjects[]` | Command name and target selectors. A held signal adds `signal`. |
| `requested_at_ms`, `expires_at_ms` | Unix milliseconds |
| `credential` | Only for credential requests. `provider` has the same fields as `requester`. `request` contains the provider name (`provider`), 1–16 ordered `references[]` and untrusted `purpose` text. Values stay out of the record. |

Review credential requests interactively with `phux approve ID`; `--yes`
cannot release credentials. On success, `approve --json ID` and
`deny --json ID` return `schema_version: 1`, `approval` (the ID) and
`decision` (`approve` or `deny`). A malformed ID exits 2 before connection.

## Plan usage

[`phux agent usage`](./reference/cli.md#phux-agent-usage) shows plan limits
from each vendor's sign-in on this machine:

| Vendor | Reads | Sends to |
| --- | --- | --- |
| Claude Code | Keychain `Claude Code-credentials`, else `~/.claude/.credentials.json` | `api.anthropic.com` |
| Codex | `$CODEX_HOME/sessions/**/rollout-*.jsonl`; `~/.codex/auth.json` when stale | `chatgpt.com` |
| Grok Build | `~/.grok/auth.json` | `cli-chat-proxy.grok.com` |

The opt-in usage plugin publishes the numbers, with an anonymous account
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
