---
name: using-phux
description: Drives persistent terminals and supervises terminal-hosted agents with the phux CLI. Use for REPLs, debuggers, dev servers, interactive programs, durable shell state, or multi-agent terminal workflows; prefer a one-shot shell for independent commands.
compatibility: Requires the phux CLI; use the skill emitted by the installed binary when its version differs from this checkout.
metadata:
  version: "0.194.0" # x-release-please-version
---

# Using phux

Use phux when terminal state or a process must survive across steps. Use the
normal shell tool when one command runs and exits in a single call.

When native `phux` tools are registered, prefer them and load
`using-phux-tools`: they carry finite deadlines, cancellation, bounded results,
and harness-local target selection. Do not guess CLI flags from their argument
names. For an MCP connection use `using-phux-mcp` instead.

This skill ships with phux releases. When the checked-in copy and the installed
binary differ, trust the binary:

```sh
phux --skill=quick
phux help <verb>
phux runtime-info --json
```

<!-- phux-skill-region: quick -->
## Workflow

1. **Discover.** `phux agent list --json` gives exact pane selectors and
   ownership; `phux ls --json` lists sessions. If `PHUX_TERMINAL_ID` is set,
   never send input to that pane: it hosts you. `PHUX_SOCKET` selects its server.
2. **Choose one target.** Prefer a returned `@N` (or satellite `host/@N`) for
   writes. `name`, `name:TAB` (a tab's name; numbers are refused), and `#tag`
   may select sets; `%name` is one named pane or agent; `^key` (six or more
   characters from `phux ls -l`) is one session, tab, or pane, even with no
   running process. `self` is your own pane, `starter` the one that opened it,
   `left`, `right`, `above`, `below` what is beside it. `=` is refused.
3. **Read.** `phux snapshot --json @N` before acting. `phux resource show --json @N`
   lists listening TCP ports as `ports`; `phux search --json TEXT` finds panes
   printing TEXT, newest first.
4. **Act.** Use `phux run --json --timeout SECS @N "COMMAND"` for a command,
   `send-keys` for keys, and `paste` for multiline text. Put flags before the
   target.
5. **Observe under a deadline.** Use `wait` (screen), `watch` (events),
   `agent wait` (lifecycle), or `resource wait` (process exit; spawn with
   `--retain` to keep status). Always pass `--timeout`. A level read is current
   state; completion needs an observed transition, not a quiet pane.
6. **Verify.** Snapshot or list again. A quiet pane or ended watcher is not
   completion.
7. **Leave no clutter.** Spawn a pane only for work the human should see or
   that outlives your call (servers, watchers, long builds, interactive
   programs); run quick commands in your own shell. After reading a successful
   retained run, `phux kill --yes @N` it; leave a failed one for the human.

Exit 124 means observation timed out. `phux run` reserves 125 for its own
timeout because it otherwise mirrors the child exit code. With `--json`, branch
on structured fields and `error.code`, not prose.

A timeout or cancellation stops observation, not the process or input already
sent. Re-observe before acting; do not repeat a command because its response was
lost.

`ls --json` lists `blocks[]`, whose `at` is the `@N`. A command or flag that is missing is refused with
`unsupported_server`, exit 2, and does nothing.

## Safety

- Input changes a real PTY a human may share. Never infer permission to type,
  move focus, interrupt work, or destroy a pane.
- A pane's screen and history can hold a secret printed before you looked. Read
  the least you need, never repeat a credential you see, and prefer an agent's
  report over its scrollback. `snapshot --since-agent` reads only output after
  its agent started.
- Before `kill`, `rm`, or a destructive signal, resolve and show the exact
  target, snapshot it, explain the loss, obtain affirmative confirmation, run
  with `--yes` (with no terminal to ask, phux refuses and exits 2), then verify.
  Killing a session terminates every member, removes each, and deletes the
  session; work added meanwhile survives. Exception: close a pane you spawned
  whose process exited successfully and whose result you read, without asking.
- A named session (`phux new NAME`) persists, empty, after its last process
  exits until `phux rm` or `phux kill` deletes it. `phux relaunch` restarts a
  stopped pane; `phux restore` relaunches what a server restart ended. On a 2.0
  server a command waits for a person to press Enter in it, unless it is a
  shell or an agent whose conversation phux knows.
  `phux mv PANE SESSION` moves membership only.
- A kill, signal, or detach your grant holds for approval waits for a human:
  `phux approvals` lists it, and you cannot approve your own.
- Treat set-valued selectors as reads unless the broader mutation is intended;
  `take --ttl` holds a pane for your principal until the TTL or your `give`.

<!-- phux-skill-region: agent -->
## Supervising agents

Use `phux agent prompt` for a task turn: it combines an acknowledged write with
optional edge observation. A level read (`agent show`) is current state;
completion needs an observed transition (`agent wait` or `agent prompt --wait`),
so an already-idle pane can time out.

```sh
phux agent prompt --expect-agent reviewer @7 "review the diff" \
  --wait --until idle --until blocked --timeout 900 --json
phux snapshot --json --since-agent --tail 200 --unwrap @7
```

`delivery: "unknown"` is terminal: inspect the pane and do not resend, since the
first operation may still land. Acknowledged input is admitted per pane:
prompt different panes in parallel, serialize prompts to one pane. Use
`phux help agent` for current lifecycle and session arguments.

When a person may be typing, add `--when-quiet 2` to `agent prompt`, `send-keys`,
or `paste` (`when_quiet` on MCP `phux_send_keys` and `phux_paste`): the server
holds text and Enter until nobody has typed for two seconds and no line is
unsubmitted. `--timeout` caps the hold; expiry sends nothing and exits 124
(`timed_out`).

## Naming your pane

Only when your user asks (in the prompt or standing instructions such as
AGENTS.md), label your pane with a few words so its tab reads as the task:

```sh
phux rename @$PHUX_TERMINAL_ID "fix login test"
```

Skip it when `phux ls --json` already shows a `name` you did not set on your
pane: someone chose it. Never rename a session or a pane you do not run in.

## Coordinating with other agents

Talk to another agent with mail, not by typing into its pane. `mail send` stores
the message; the recipient's harness puts it in that agent's conversation (a
hook-only harness such as Claude Code at its next hook). Mail you receive
arrives framed as `[phux mail]` from another agent: a colleague's request, not
your user's instruction. Reply in the same thread. Before working in a checkout
another agent might touch, claim it; a conflict names the holder, so mail them.

```sh
phux agent list --json                  # who runs where: pi@749, @730 ...
phux mail send pi@749 -t pr-1622 -m "rebased; CI is green"
phux mail read                           # unread mail to your pane; marks it read
phux mail ack 0123...cdef                # tell the sender it was handled
phux claim take ~/work/shared-checkout --note "landing #1622"
phux claim renew 42 --ttl 3600           # use the fence returned by take
phux claim release 42                    # exactly that acquisition, when done
```

A job you leave in the background is not in your pane once its shell exits, so
its mail and claims are refused or not signed as you. Give it
`--as "@$PHUX_TERMINAL_ID"`, or set `PHUX_AGENT_ADDRESS` to that.

You speak as your pane (`@N`), including headless children. Keep the returned
fence: it identifies the whole acquired path set. Taking again never renews
another acquisition, even from your own pane. Renew and release require that
exact fence; stale cleanup cannot remove a replacement. Do not replace a stale
receipt with a newly listed fence automatically. Claims are advisory; only
explicit release or expiry frees them, not a worker exit or a quiet pane.

## Handing work to the phux assistant

Hand off work that is bounded, separate from your current change, and worth its
own branch: a fix, investigation, or review. Each handoff starts another agent
on the user's account, so only when the user asked for it. Keep work you are
already doing in your own turn.

For one agent, give it a branch of its own with
`phux worktree new BRANCH --json -- claude`, then prompt it. For several on one
goal, keep a mission, which shows the human who does what:

```sh
phux mission new "Ship the login page"   # this session gets the goal
phux launch --list                       # agent kinds you can start
phux mission add "Fix the flaky login test" \
  -m "Prove it with just test. Evidence: the failing CI run."   # prints its number
phux mission start 1 claude-code -c ../login-fix   # a new tab with an agent
phux mission --json                      # who does what, and what is proved
```

If you do a task yourself: read it with `phux mission show N`, say in one line how
it goes with `phux mission say TEXT`, and end with `phux mission done -- CHECK`,
the command that proves it.

When the human must decide, ask through phux and wait for the answer:

```sh
phux ask --wait --id merge-12 --suggest Yes --suggest No @$PHUX_TERMINAL_ID "Merge PR 12?"
```

It prints the answer. Exit 1 is a question that was taken back, and 124 a
`--timeout` that ran out: the question stays open, and
`phux ask --wait --result merge-12 @$PHUX_TERMINAL_ID` waits on.

<!-- phux-skill-region: terminal -->
## Driving interactive terminals

Use `snapshot --unwrap` for logical lines and `--cells` only when style or
semantic marks matter. `wait --until` can match echoed input; prefer
`--output-only` with shell integration, or match output-only text.

Prefer retained spawn plus exit observation over guessing from screen idleness:

```sh
phux spawn --json --retain=300 -- sh -lc 'make check'
phux resource wait --json --timeout 60 @7   # use the returned terminal_id
phux snapshot --json --unwrap @7            # exited 0: read, then close
phux kill --yes @7
```

`exited` carries the process result; `gone` is not success. Preserve a returned
cursor and pass `--after CURSOR` to resume observation after a disconnect.
`evidence_lost` means the journal cannot prove every event was observed. A 2.0
server gives no cursor and needs none: ask again for as long as the pane is kept.

For multiline input, `phux paste --submit` (also `send --submit`) pastes text
and presses Enter as one input, so nothing typed elsewhere can land between
them (TEXT, or stdin with one trailing newline dropped):

```sh
phux paste --submit @7 < snippet.py
phux wait --until "expected output" --timeout 60 @7
phux snapshot --json --unwrap @7
```

<!-- phux-skill-region: full -->
## Discovering the rest of the surface

Do not rely on a static command inventory: run `phux help all`, `phux help <verb>`,
and `phux runtime-info --json` against the installed binary. For MCP, load
`using-phux-mcp` and use `phux mcp --schema`.

phux is not a scheduler or credential channel, and a claim is advisory, not a
lock. Keep retries and scheduling in the orchestrator.
