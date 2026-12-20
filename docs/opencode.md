---
group: automate
order: 7
nav: OpenCode
---

# OpenCode terminal tabs

Open a shell in an OpenCode Desktop tab, close the tab, then pick up the same
shell in another terminal. OpenCode handles the tabs and keyboard focus.
The local phux server keeps the shell running.

## Install

On the machine running OpenCode, [install phux](./install.md) and check
that the CLI supports single-terminal clients:

```sh
phux native --help
```

For OpenCode 2.2 or later, install the package once:

```sh
opencode plugin add @phux/opencode
```

The package includes agent tools and a terminal companion. Desktop tabs
require a writable local session and the experimental GUI contract 1.20
(OpenCode Desktop 2.6.5). Use version 0.15.4 or newer of `@phux/opencode`
for the tab opening fixes. The [Rune fleet panel](../integrations/opencode-rune/README.md)
is a separate integration. OpenCode 1.x users can install the
[server integration](../integrations/opencode-v2/README.md) with `opencode plugin @phux/opencode`.

## Verify and reconnect

1. Run `opencode plugin list` and look for `phux`. The background service
   can take a few seconds to reload after adding or removing a plugin.
   Check again if the list is stale. Reopen Desktop if needed.
2. In a local conversation, enter `/phux`. Expect a single shell prompt
   in the project directory. In that shell, print its address:

   ```sh
   echo "Phux @$PHUX_TERMINAL_ID"
   ```

3. Close the tab or press **Ctrl-]** to detach. From another terminal,
   run `phux ls opencode`. Find the same address in the running panes.
4. If the address was `@7`, enter `/phux @7` in Desktop or run
   `phux native attach @7` in another terminal. Replace `@7` with your
   address. Use the same server and socket. The address grants no access
   by itself. Run `exit` in the shell when you want to end it.

If the tab stays hidden, check `/terminal` and `phux ls opencode` before
creating another shell. If you see the whole multiplexer, detach from
the old `phux attach` client and open a fresh tab. If Desktop can't find
the CLI, [configure the executable and socket](../integrations/opencode-v2/README.md).

## Optional: use phux for every new terminal

`/terminal` toggles OpenCode's own terminal. To start new tabs in phux
automatically on macOS with zsh, put this block before prompt setup in
`~/.zshrc`. Adjust the executable path to match `command -v phux`.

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

New interactive zsh shells started directly by `opencode-pty` print their
phux address above the prompt. This includes tabs outside Desktop. Existing
tabs and noninteractive commands keep their current behavior.

## Update

```sh
opencode plugin check @phux/opencode
opencode plugin update @phux/opencode
```

## Remove

```sh
opencode plugin remove @phux/opencode
```

The removal command matches the exact configured package. For example,
if you pinned `@phux/opencode@0.15.4`, run `opencode plugin remove @phux/opencode@0.15.4`.
Remove the optional block from `~/.zshrc` separately if you added it.
Reopen OpenCode and check `opencode plugin list`. If you installed from
a local path, remove that path from the `plugins` list in your OpenCode
configuration instead. Removing the plugin leaves the phux CLI and
running shells in place.
