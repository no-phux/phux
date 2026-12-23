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
SESSION  STATUS
api      needs you (1 agent waiting)
```

`phux attach api` takes you to the question.

**Still says `1 running` while OpenCode is asking?** Run `opencode plugin list`
and look for `phux`, then quit OpenCode and start it again.

## What you get

- **Mail that wakes it up.** Another agent can hand OpenCode a job while it sits
  idle.
- **Panes for OpenCode.** Try "Start the dev server in a phux pane and tell me
  when it's ready." It keeps using its own shell for quick commands.
- **A list of who's waiting.** <kbd>Ctrl+A</kbd> then <kbd>q</kbd> jumps to the
  agent that needs you.

<a id="verify-and-reconnect"></a>

## In OpenCode Desktop

The plugin also puts phux terminals inside OpenCode Desktop, as tabs you can
close without ending what runs in them.

In a local conversation, enter `/phux`. A tab opens with a shell in your project.
Ask it for its address:

```sh
echo "@$PHUX_TERMINAL_ID"
```

Say it answers `@7`. Start something, close the tab, then enter `/phux @7`. It's
still running. You can open the same shell from any other terminal too:

```sh
phux native attach @7
```

<kbd>Ctrl+]</kbd> steps out of it again, and `exit` ends it.

**The tab stays hidden?** Look in `/terminal`, and find the shell with
`phux ls opencode`, before you make another one.

## Optional: use phux for every new terminal

On macOS with zsh, this makes every new OpenCode terminal a phux one. Put it in
`~/.zshrc`, before your prompt setup:

```zsh
# Begin phux for OpenCode
if [[ -o interactive && -t 0 && -t 1 && -z $ZSH_EXECUTION_STRING &&
      -z $PHUX_TERMINAL_ID && -x $HOME/.local/bin/phux &&
      $(/bin/ps -p "$PPID" -o comm=) == */opencode-pty ]]; then
  exec "$HOME/.local/bin/phux" native create -s opencode -c "$PWD" -- /bin/zsh -fc \
    'print -r -- "Phux @${PHUX_TERMINAL_ID}"; exec /bin/zsh'
fi
# End phux for OpenCode
```

Each new tab prints its phux address above the prompt. If `command -v phux`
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
