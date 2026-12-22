---
group: agents
order: 6
---

# Grok

Run Grok in phux and it keeps working when you close the terminal, you can see
when it needs you, and it can open panes of its own.

![Two Grok sessions in the phux desktop app. The one in api is fixing tests. The sidebar marks the one in web as "needs you".](./assets/grok.webp)
*Grok works in api. The one in web has a question.*

## Set it up

[Install phux](./install.md) first. Then download the plugin and install it,
once:

```sh
git clone --depth 1 https://github.com/no-phux/phux
grok plugin install ./phux/integrations/grok --trust
```

Keep the `phux` folder; Grok uses the plugin from there.

Go to a project and start Grok in a phux session:

```sh
phux new api -- grok
```

## See that it worked

Send Grok a first message. Then press <kbd>Ctrl+A</kbd>, let go, and press
<kbd>d</kbd>. Grok carries on without you. When it asks you something, you'll
see:

```text
$ phux ls
SESSION  STATUS
api      needs you (1 agent waiting)
```

`phux attach api` takes you to the question.

**Still says `1 running` while Grok is asking?** Run `grok plugin list` and look
for `phux`, then quit Grok and start it again.

## What you get

- **A list of who's waiting.** With several agents open, <kbd>Ctrl+A</kbd> then
  <kbd>q</kbd> jumps to the one that needs you.
- **Panes for Grok.** Try "Start the dev server in a new phux pane and tell me
  when it's ready." You both see the same pane.
- **Messages from other agents.** Grok reads them at its next step. If it's
  sitting idle, they wait until you write to it.

## Good to know

- **Why not the plugin marketplace?** Grok gives the download 15 seconds, and
  ours takes longer. When we tried it, it timed out every time.
- **Use Claude Code too?** Grok also loads Claude's plugins. Install this one as
  well, or phux will think your Grok is a Claude.
- To let your phone show the conversation, the plugin passes it to the phux
  server on your computer. `PHUX_AGENT_TRANSCRIPT=0` turns that off.
- To remove it: `grok plugin uninstall phux`.

## Next

Start a second agent, and [let them work together](./agent-quickstart.md).
