---
group: everyday
order: 2
nav: Agents working together
---

# Agents working together

Let one agent finish a job and hand it to another, while you do something else.
It takes one sentence to each.

## Start two agents

[Set phux up for your agent](./agents.md) first. Say one agent works on your API
and one on the site that uses it. Start the first:

```sh
phux new api -c ~/src/api -- claude
```

Press <kbd>Ctrl+A</kbd> then <kbd>d</kbd> to step out, and start the second:

```sh
phux new web -c ~/src/web -- claude
```

If both would edit the same project, give each its own checkout, such as a git
worktree.

## Hand off a result

Tell the one in `api`:

> Change the login endpoint to return the user and a token. When it's done, find
> the agent in the web session with phux and mail it what changed.

Tell the one in `web`:

> When mail arrives about the login endpoint, update the login page to match.

Then leave them to it. The first agent does its work and writes to the second:

```text
… @1 -> @2  [login]
    The login endpoint now returns user and token.
```

Pi, Oh My Pi and OpenCode start on new mail by themselves. Claude Code and Grok
see it at their next step. Codex looks when you ask it to.

`phux ls` tells you if anyone is stuck:

```text
SESSION  STATUS
web      needs you (1 agent waiting)
api      1 running
```

On a phux 2.0 server the column `NEEDS YOU` counts them instead.

## Send one yourself

Every pane has a number. Find it, then write to it:

```sh
phux ls -l web
phux mail send @2 -t login -m 'Keep the old field until Friday.'
```

Use the number, not the session's name, or the agent won't see it.

## Stay out of each other's files

Ask your agents to claim what they're working on. It looks like this:

```text
$ phux claim take src/auth --note 'fixing login'
$ phux claim list
/home/me/src/api/src/auth  @1  exclusive fence 1  60m left  fixing login
```

If another agent wants the same folder, phux tells it who has it. A claim is a
note on the door, not a lock: it runs out after an hour, and nothing stops an
agent that doesn't ask.

<a id="drive-a-pane"></a>

## Give one a job from a script

```sh
phux agent prompt --wait --timeout 600 @2 'Run the login tests.'
phux snapshot --tail 20 @2
```

The first line types the job in and waits until the agent finishes or needs you.
The second shows what it said. If phux says it isn't sure the job arrived, look
before you send it again.

## If the mail doesn't arrive

- **The agent never mentions it**: check that its plugin is installed, on
  [your agent's page](./agents.md).
- **It went to the wrong place**: `phux mail read --as @2 --peek` shows what's
  waiting for pane 2, without marking it read.

## Call phux from a program

Your own program can do all of this. Add `--json` to a command and read the
answer:

```sh
phux agent list --json
```

[Everything a program can do](./building.md) ·
<a id="run-without-a-terminal"></a>[Running without a terminal](./scripting.md#run-without-a-terminal)

## Next

See your agents from [another machine](./remote.md).
