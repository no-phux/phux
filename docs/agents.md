---
group: agents
order: 0
nav: Pick your agent
---

# Pick your agent

Run your coding agents in phux and you can see which one is waiting for you,
close the terminal without stopping them, and answer from your desk or your phone.

## Agent setup

Setup is one plugin, and then you start your agent the way you always do.

- [Claude Code](./claude-code.md)
- [Codex](./codex.md)
- [OpenCode](./opencode.md)
- [Pi](./pi.md)
- [Oh My Pi](./omp.md)
- [Grok](./grok.md)
- [Any other agent](./other-agents.md)

## What changes

**Tabs follow the work.** When an agent sets its terminal title to a task like
`Fix login`, the pane and its unnamed tab show that task automatically.
Names you give tabs or panes take priority. The pane ID stays the same.

**You stop checking.** Ask phux instead of clicking through terminals:

```text
$ phux ls
SESSION  STATUS
web      needs you (1 agent waiting)
api      1 running
```

On a phux 2.0 server the column `NEEDS YOU` counts them instead.

Inside phux, `C-a q` jumps to the agent that needs you, and `C-a Q` takes you
back to what you were doing.

**They keep working.** Your agents belong to phux, not to the terminal you
opened them in. Close it, or lose your connection, and they carry on.

**They get terminals too.** With its plugin installed, your agent can start a
dev server in a pane, read what it prints and stop it later. You can watch, or
take over the keyboard. Try asking:

> Start the dev server in a new phux pane and tell me when it's ready.

**They can work together.** Agents leave each other messages and say which
files they're changing. [Agents working together](./agent-quickstart.md).

## MCP

No plugin for your agent? If it can use MCP servers, give it this command to
run. It gets the same terminal tools:

```sh
phux mcp
```

phux also recognizes several agents by what's on their screen, so many show up
in `phux agent list` with no setup at all.
[Any other agent](./other-agents.md).

## Before you hand over the keys

An agent with phux tools can type into your other panes, as you. It's told to
leave the one you're using alone, but that's good manners, not a locked door.
[What an agent can and can't do](./agent-reference.md#safety).

## Looking for something?

The details live in [Agent commands and states](./agent-reference.md):

- <a id="agent-states"></a>[What `working`, `blocked`, `idle`, `done` and `unknown` mean](./agent-reference.md#agent-states)
- [Ask you from a script or an agent, and wait for your answer](./building.md#read-and-answer-asks)
- <a id="driving-an-agent-in-a-pane"></a>[Prompt, answer and wait for an agent from a script](./agent-reference.md#driving-an-agent-in-a-pane)
- <a id="mail-and-path-claims"></a>[Mail and path claims](./agent-reference.md#mail-and-path-claims)
- <a id="mail-across-a-hub"></a>[Mail between machines](./agent-reference.md#mail-across-a-hub)
- <a id="hand-off-through-a-share"></a>[Hand off files through a share](./agent-reference.md#hand-off-through-a-share)
- <a id="launch-from-any-terminal"></a>[Make plain `claude` or `codex` start inside phux](./agent-reference.md#launch-from-any-terminal)
- <a id="skill-setup"></a>[Teach your agents phux with a skill](./agent-reference.md#skill-setup)
- <a id="agents-without-an-integration"></a>[Report state from any program](./agent-reference.md#agents-without-an-integration)
- <a id="safety"></a>[Safety](./agent-reference.md#safety)
- <a id="approval-records"></a>[Approval records](./agent-reference.md#approval-records)
- <a id="plan-usage"></a>[Plan usage](./agent-reference.md#plan-usage)
- <a id="commands-agents-use"></a>[Every command agents use](./agent-reference.md#commands-agents-use)
