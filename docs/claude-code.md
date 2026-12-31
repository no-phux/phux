---
group: agents
order: 1
---

# Claude Code

Run Claude Code in phux and you'll know the moment it needs you. It keeps
working when you close the terminal, and it can open panes of its own.

![Two Claude Code sessions in the phux desktop app. The one called api is fixing tests. The sidebar marks the one called web as "needs you".](./assets/claude-code.webp)
*One Claude is busy in api. The one in web has a question.*

## Set it up

[Install phux](./install.md) first. Then add the plugin, once:

```sh
claude plugin marketplace add no-phux/phux
claude plugin install phux@phux
```

Go to a project and start Claude in a phux session:

```sh
phux new api -- claude
```

It's the Claude you know. If one was already open, start a new one; plugins load
when Claude starts.

## See that it worked

Send Claude a first message, then press <kbd>Ctrl+A</kbd>, let go, and
press <kbd>d</kbd> to step out. Your prompt is
back and Claude is still going. The next time it asks you something, you'll see:

```text
$ phux ls
SESSION  TABS  BLOCKS  NEEDS YOU
api      1     1       1
```

`phux attach api` takes you to the question.

**No `NEEDS YOU` while Claude is asking?** That Claude started without
the plugin. Check that `claude plugin list` shows `phux@phux` as enabled, then
quit Claude and start it again.

## What you get

- **A tap on the shoulder.** With several agents open, <kbd>Ctrl+A</kbd> then
  <kbd>q</kbd> jumps to the one that needs you.
- **Panes for Claude.** Try "Start the dev server in a new phux pane and
  tell me when it's ready." You both see the same pane.
- **Messages from other agents.** Claude reads them at its next step. If it's
  sitting idle, they wait until you write to it.
- **Claude on your phone.** [Pair it](./clients.md#phones), see what Claude is
  asking, and type your answer from the sofa. The phone apps are in beta.

![Claude Code on a phone, asking to run git push. Its numbered answers fill the lower half of the screen.](./assets/claude-code-phone.webp)
*The same question, on a phone.*

## Good to know

- Claude's auto mode asks for permission less often, so you'll see `needs you`
  less often too.
- To let your phone show the conversation, the plugin passes it to the phux
  server on your computer. Start Claude with `PHUX_AGENT_TRANSCRIPT=0` to turn
  that off.
- To see what you and Claude said in place of its terminal on phux 2.0, install the
  [claude-talk plugin](../plugins/claude-talk/README.md). It is new, and it only reads.
- To remove it: `claude plugin uninstall phux@phux`.

## Next

Start a second agent, and [let them work together](./agent-quickstart.md).
