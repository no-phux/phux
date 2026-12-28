---
group: agents
order: 3
---

# OpenCode

Run OpenCode in phux and it keeps going when you close the terminal, tells you
when it needs you, and picks up messages from your other agents by itself.

![Two OpenCode sessions in the phux desktop app. The one in api is fixing tests. The sidebar marks the one in web as "needs you".](./assets/opencode.webp)
*OpenCode works in api. The one in web has a question.*

## Install

[Install phux](./install.md) first. Then add the plugin, once:

```sh
opencode plugin add @phux/opencode
```

On OpenCode 1.x, leave out `add`.

Go to a project and start OpenCode in a phux session:

```sh
phux new api -- opencode
```

## See that it worked

Send OpenCode a first message. Then press <kbd>Ctrl+A</kbd>, let go, and press
<kbd>d</kbd>. OpenCode carries on without you. When it asks for permission,
you'll see:

```text
$ phux ls
SESSION  TABS  BLOCKS  NEEDS YOU
api      1     1       1
```

`phux attach api` takes you to the question.

**No `NEEDS YOU` while OpenCode is asking?** Run `opencode plugin list`
and look for `phux`, then quit OpenCode and start it again.

## What you get

- **Mail that wakes it up.** Another agent can hand OpenCode a job while it sits
  idle.
- **Panes for OpenCode.** Try "Start the dev server in a phux pane and tell me
  when it's ready." It keeps using its own shell for quick commands.
- **A list of who's waiting.** <kbd>Ctrl+A</kbd> then <kbd>q</kbd> jumps to the
  agent that needs you.

OpenCode 2.2 and later also passes the conversation to the phux server on your
computer, so that you can read it in the app and on your phone. Start OpenCode
with `PHUX_AGENT_TRANSCRIPT=0` to turn that off.

<a id="verify-and-reconnect"></a>

## In OpenCode Desktop

The plugin also puts phux sessions inside OpenCode Desktop, as tabs you can
close without ending what runs in them.

In a local conversation, enter `/phux`. A tab opens with a shell in your project,
in a session of its own. `phux ls` has its name.

Say it is `work`. Start something, close the tab, then enter `/phux work`. It's
still running. You can open the same session from any other terminal too:

```sh
phux attach work
```

<kbd>Ctrl+A</kbd> then <kbd>d</kbd> steps out of it again, and `exit` ends it.

**The tab stays hidden?** Look in `/terminal`, and find the session with
`phux ls`, before you make another one.

## Optional: use phux for every new terminal

On macOS with zsh, this makes every new OpenCode terminal a phux one. Put it in
`~/.zshrc`, before your prompt setup:

```zsh
# Begin phux for OpenCode
if [[ -o interactive && -t 0 && -t 1 && -z $ZSH_EXECUTION_STRING &&
      -z $PHUX_TERMINAL_ID && -x $HOME/.local/bin/phux &&
      $(/bin/ps -p "$PPID" -o comm=) == */opencode-pty ]]; then
  exec "$HOME/.local/bin/phux" new -c "$PWD"
fi
# End phux for OpenCode
```

If `command -v phux`
prints another path than `~/.local/bin/phux`, change it in both places.

## Update

```sh
opencode plugin update @phux/opencode
```

## Remove

```sh
opencode plugin remove @phux/opencode
```

If you added the block to `~/.zshrc`, take that out too. Your running shells stay
open. If you pinned a version, name it: `@phux/opencode@VERSION`.

[More settings](../integrations/opencode-v2/README.md), such as another phux
path or socket.

## Next

Give OpenCode a colleague: [agents working together](./agent-quickstart.md).
