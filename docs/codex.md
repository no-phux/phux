---
group: agents
order: 2
---

# Codex

Run Codex in phux and you can walk away from it. It keeps working when you close
the terminal, you can see when it needs you, and it can open panes of its own.

![Two Codex sessions in the phux desktop app. The one in api is fixing tests. The sidebar marks the one in web as "needs you".](./assets/codex.webp)
*Codex works in api. The one in web has a question.*

## Set it up

[Install phux](./install.md) first. Then add the plugin, once:

```sh
codex plugin marketplace add no-phux/phux
codex plugin add phux@phux
```

Go to a project and start Codex in a phux session:

```sh
phux new api -- codex
```

If a Codex was already open, start a new one; plugins load when Codex starts.

## See that it worked

Ask Codex this:

> Which phux panes are running right now?

It looks for itself and lists them, its own pane included. Now press
<kbd>Ctrl+A</kbd>, let go, and press <kbd>d</kbd>. Codex carries on without you.
When it wants permission for something, you'll see:

```text
$ phux ls
SESSION  STATUS
api      needs you (1 agent waiting)
```

`phux attach api` takes you to the question.

**Codex doesn't know about phux?** Run `codex plugin list`. It should show
`phux@phux` as installed and enabled. Then quit Codex and start it again.

## What you get

- **Panes for Codex.** Try "Start the dev server in a new phux pane and tell me
  when it's ready." You both see the same pane.
- **A list of who's waiting.** With several agents open, <kbd>Ctrl+A</kbd> then
  <kbd>q</kbd> jumps to the one that needs you.
- **Messages from other agents.** Codex reads them when you ask: "Check your
  phux mail."

## Good to know

- phux knows what Codex is doing by reading its screen, so it can miss a
  question that looks unusual.
- To remove it: `codex plugin remove phux@phux`.

## Next

Start a second agent, and [let them work together](./agent-quickstart.md).
