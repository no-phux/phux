# phux Neovim

One Neovim runs behind your physical panes. Buffers, registers, undo, language
servers **and modal/command state** are shared. This is not two independent
editing sessions. `:split` and `:vsplit` open real phux panes where Neovim puts
the window; closing a pane closes its window. Floats, completion menus and local
statuslines stay inside their owning pane.

This is [neorex](https://github.com/alexrlocke/neorex)'s idea, for phux. It is a
separate executable with its own Cargo workspace and no phux-crate dependency.
It uses the ordinary `phux` command, pane environment and terminal.

## Install

Needs Neovim (qualified with **0.12.6**), Cargo and Python 3 to build:

```sh
phux plugin install no-phux/phux/plugins/nvim --yes
phux config reload
```

Open **Neovim (panes)** from the palette. The manifest launches the package's
regular executable `bin/phux-nvim`. For a local development build:

```sh
python3 plugins/nvim/build.py
plugins/nvim/bin/phux-nvim some/file.txt  # inside a phux pane
```

`build.py` uses a unique external temporary target directory, reads the actual
executable from Cargo's compiler-artifact JSON (including with Cargo wrappers),
and copies/dereferences only that regular executable into `bin`. It creates no
package-local target/cache or symlinks. The standalone workspace stays separate.
Managed builds receive `PHUX_PLUGIN_ROOT` and `PHUX_PLUGIN_STATE` from phux;
plugin roots are immutable revisions and persistent plugin data belongs in the
supplied state directory. This plugin does not redirect your Neovim config or
state. Its transient socket/log live in an owned mode-0700, short-path runtime
directory, cleaned by the daemon even after the launch pane closes.

## Physical input and navigation

**The pane receiving input determines the destination window.** Each nonempty
decoded batch captures that pane's window until delivered or explicitly refused.
Completed editing units run in arrival order. An unfinished mapping/command may
accept its own pane's key continuation ahead of queued peers, without selecting
a different window or overtaking that owner's earlier paste/mouse input. A
failed/closed target never falls through to Neovim's global current window.

Use native phux controls for cross-pane navigation and resizing. With default
bindings, `Ctrl-a` then `h/j/k/l` focuses a neighbouring physical pane;
`Ctrl-a` then `H/J/K/L` resizes it. Focus belongs to the invoking client,
not to Neovim. The qualification gate also requires resize arrangement isolation
between viewers; that is a phux client contract, not editor focus synchronization.
A terminal app does not have authority to move a client's focus.

Ordinary Neovim commands such as `<C-w>w` or `:wincmd` may still change **global
editor state**, but they do not move either attached client's physical focus.
The next input batch delivered to a physical pane selects that pane's window
again. Focus-away/return does not require a corrective click. A legitimate
focused float/subcontext in the same pane is retained.

Delivery is serialized across panes. `nvim_input` replies only acknowledge
queueing. The processing fence is a generation-tagged **Neovim `SafeState`**:
no typeahead, mapping, operator, completion or half-command remains. Arming the
fence never injects a synthetic key, so separately read `j`/`k` mappings and
leader/expression mappings keep Neovim's normal timeout behavior. Both the arm
reply and matching SafeState must arrive. A fast owner-only continuation lane
can finish a blocking prefix while the deferred fence RPC waits; each submitted
continuation invalidates all older fence generations. Peers cannot select a
window until the final generation completes. Global `WinEnter` reports remain
rendering information, never client-focus authority.

Because modal/command state is shared, do not start independent simultaneous
commands in different panes. A half-entered `<C-w>` or operator must be completed
by its own pane, or settle naturally, before a peer's queued input can run.
Shared insert/visual/command-line/operator state is not isolated per viewer.

### Bounded input and progress

A reservation is acquired **before allocating/reading a pane frame's body** and
follows it through the socket reader, daemon event queue, partial parser state,
decoded batches and processing fence. The aggregate retained ingress budget is
**256 KiB raw input / 64 frames**, with a **16 KiB per-frame** cap. Decoded text
and event structures have bounded expansion; 256 KiB is not a claim about total
process heap or Neovim buffer size. Long unterminated escape sequences retain
reservations too. Neovim replies/control events use an independent admission
lane, so a full input budget cannot block the editor's reply.

Overflow explicitly refuses queued work, logs the admission high-water values,
and stops this editor rather than partially dropping a paste or redirecting it.
Every active delivery (including its owner continuations) has a fixed **10s
progress deadline**. Stalled startup is bounded too; an RPC pipe write/flush
burst has a **1s deadline** that short successful writes cannot extend. Shutdown signals only the daemon's own recorded child:
SIGHUP for preservation, then at most 1s grace before forced termination/reaping.
Swap preservation is best-effort; forced termination can lose unsaved edits.
Input-buffer errors likewise fail closed. Very slow user mappings/commands can
therefore stop this shared editor instead of consuming unbounded memory or
waiting forever; this is an availability limit, not a sandbox guarantee.

## How it works

The launcher starts a daemon detached from its process group, then becomes a
pane helper. The daemon runs `nvim --embed` with `ext_multigrid`, making each
window external with its own grid. Each new window gets a pane from `phux
spawn`, with a helper relaying input/resizes and receiving changed-cell frames.
When a helper exits, phux closes its pane; when a pane disappears, the daemon
closes its window. Closing the launch pane does not kill the editor's other
panes.

## Limitations

- `<C-w>` resize, swap and move commands do not rearrange phux. Use native pane
  controls; internal window commands do not acquire client UI authority.
- Window-arranging Neovim plugins (sidebars/layout managers) may not get their
  expected placement. Neovim tab pages are not phux tabs.
- No external command line/messages: long messages still show "Press ENTER".
- Local panes only: daemon and helpers share a machine.
- Each physical terminal has one effective grid size, not a separate Neovim
  grid size for every viewer. Client viewports may differ.

## Qualification

Build the **same checkout's development CLI**, then:

```sh
just nvim-check /absolute/path/to/dev/phux
```

The standalone gate runs Rust state-machine/fake-RPC-response regressions,
real clean-Neovim slow-mapping and cross-read prefix tests, a two-helper actual
daemon test for queued peers and bounded stalled-mapping/paste/deadline behavior,
split/close/quit and
launch-pane-survival tests, and **two actual attached TUI PTYs with different
viewports and different buffers**. It checks adversarial A/B/A edits with
delayed selection, internal `<C-w>` plus native focus-away/return, peer input
focus and arrangement isolation, real Neovim text-grid/statusline sizes, and a
focused float. CLI injection and generic pickers are not substitutes for the
attached-client assertions.

CI's ordinary native lane provisions checksummed Neovim 0.12.6 and runs this
gate. Python test dependencies are pinned in `tests/requirements.txt` and
installed into a throwaway external venv. Tests use private servers/listeners,
signal only recorded processes they started, reap them and remove scratch state.
The Neovim test listener is test-only, not a plugin focus bridge or new API.
