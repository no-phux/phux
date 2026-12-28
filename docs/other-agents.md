---
group: agents
order: 7
nav: Any other agent
---

# Any other agent

phux runs anything that runs in a terminal. If your agent isn't on the list, it
still survives a closed terminal, and there are two easy ways to give it more.

## Just run it

```sh
phux new api -- your-agent
```

Press <kbd>Ctrl+A</kbd>, let go, and press <kbd>d</kbd>. Your agent keeps
working. `phux attach api` brings you back.

phux already knows a few more agents by what they put on screen: Aider, Amp,
Cursor, Gemini and Goose. To see whether yours is one of them, look for it in:

```sh
phux agent list
```

## Give it panes

If your agent can use MCP servers, add one that runs this command:

```sh
phux mcp
```

Most agents want it in a settings file, like this:

```json
{
  "mcpServers": {
    "phux": {
      "command": "phux",
      "args": ["mcp"]
    }
  }
}
```

Restart the agent and ask it, "Which phux panes are running right now?" It
should look, and list them. [More about MCP](https://docs.phux.sh/terminal-mcp).

## Let it say when it needs you

If you can change the program, or wrap it in a script, have it print one line:

```sh
printf '\033]7501;state=blocked:kind=permission:app=mytool\033\\'
```

phux catches that line, so it never shows on screen. Now you'll see:

```text
$ phux ls
SESSION  TABS  BLOCKS  NEEDS YOU
api      1     1       1
```

Print it again with `state=working` when it gets going, and `state=done` when
it's finished. [Everything you can report](./program-protocol.md).

## Next

Know [who's waiting for you](https://docs.phux.sh/agent-waiting) without looking
for them.
