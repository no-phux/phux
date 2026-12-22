---
group: agents
order: 5
---

# Oh My Pi

Run Oh My Pi in phux and it keeps going when you close the terminal, tells you
when it needs you, and picks up messages from your other agents by itself.

## Set it up

[Install phux](./install.md) first. Then add the plugin, once:

```sh
omp plugin install @phux/omp
```

Go to a project and start it in a phux session:

```sh
phux new api -- omp
```

If one was already open, start a new one so it loads the plugin.

## See that it worked

Type `/phux-status`. It names the pane it's running in and says whether it can
reach phux.

Now press <kbd>Ctrl+A</kbd>, let go, and press <kbd>d</kbd>. Oh My Pi carries on
without you. When it asks for approval, you'll see:

```text
$ phux ls
SESSION  STATUS
api      needs you (1 agent waiting)
```

`phux attach api` takes you to the question.

**No `/phux-status`?** Run `omp plugin list` and look for `@phux/omp`, then quit
and start it again.

## What you get

- **Mail that wakes it up.** Another agent can hand it a job while it sits idle.
- **Panes of its own.** Try "Start the dev server in a new phux pane and tell me
  when it's ready." You both see the same pane.
- **A list of who's waiting.** <kbd>Ctrl+A</kbd> then <kbd>q</kbd> jumps to the
  agent that needs you.

## Good to know

- To get a newer version: `omp plugin upgrade @phux/omp`.
- To remove it: `omp plugin uninstall @phux/omp`.

## Next

Give it a colleague: [agents working together](./agent-quickstart.md).
