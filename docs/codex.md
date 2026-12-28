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

The first time, Codex says **Hooks need review**. They tell phux what Codex does.
Choose **Trust all and continue**.

If a Codex was already open, start a new one; plugins load when Codex starts.

## See that it worked

Ask Codex this:

> Which phux panes are running right now?

It looks for itself and lists them, its own pane included. Now press
<kbd>Ctrl+A</kbd>, let go, and press <kbd>d</kbd>. Codex carries on without you.
When it wants permission for something, you'll see:

```text
$ phux ls
SESSION  TABS  BLOCKS  NEEDS YOU
api      1     1       1
```

`phux attach api` takes you to the question.

**No `NEEDS YOU` while Codex is asking?** Type `/hooks` in Codex and
press <kbd>t</kbd> to trust the ones from phux.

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

- Without the hooks, phux reads Codex's screen. It can then miss a question that
  looks unusual, and it can't bring your conversation back after a restart.
- By default every Codex you open shares one background server, and its hooks
  can't tell one Codex from another. phux then still shows what each one does,
  but not which conversation it has. To give each Codex its own server, add this
  to `~/.codex/config.toml` and start Codex anew:

  ```toml
  [features]
  daemon_auto_start = false
  ```

  With the shared one, the phux tools of every Codex also speak for the pane of
  the first, so do this if you run more than one.
- After `/new`, phux learns of the new conversation at your first message in it.
- To let you read the conversation in the app and on your phone, the plugin
  passes it to the phux server on your computer. Start Codex with
  `PHUX_AGENT_TRANSCRIPT=0` to turn that off.
- To remove it: `codex plugin remove phux@phux`.

## Next

Start a second agent, and [let them work together](./agent-quickstart.md).
