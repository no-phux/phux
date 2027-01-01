---
group: everyday
order: 5
nav: When something breaks
---

# When something breaks

Start with one command. It checks your whole setup, says what's wrong, and tells
you how to fix it.

```sh
phux doctor
```

If the trouble is with another machine, ask that one:

```sh
phux doctor --remote mini
```

<a id="what-works-here"></a>

At the end it lists what works on this computer and what's switched off. Switched
off isn't broken; it tells you how to turn it on.

## Something is gone

**I closed a pane by mistake.** Run `phux reopen` right away. A pane or tab
closed in the terminal client or the desktop app runs on for ten minutes, and
comes back with everything still running. Until then `phux ls NAME` lists it as
`closing`. `phux kill` ends a pane at once, and so does closing the last pane
of a session made with `--ephemeral`: the session ends with it.

<a id="after-a-crash-or-reboot"></a>

**My programs ended.** The computer or the phux server restarted. Your sessions
are still there. `phux restore` starts what it can:
[After a restart](./recovery.md).

**My sessions aren't listed.** Look at the `Instance` line in `phux doctor`. A
phux you built yourself keeps its own, separate sessions.

<a id="the-server"></a>

## It won't start or connect

**`no server running`.** Run `phux`. That starts it. If it adds that the service
failed, `journalctl --user -u UNIT` with the unit it names says more.

**`can't enter ..., so this shell began at home`.** The folder is gone, or phux
isn't allowed in it. A command isn't moved like this: if phux can't enter its folder,
it doesn't start, and phux names the folder.

**It still won't start.** It's usually a mistake in your settings file. This
points at the line:

```sh
phux config check
```

**It keeps restarting.** `phux doctor` names the log to read. If you set up the
service long ago, `phux service reconcile` brings it up to date.

<a id="versions"></a>

**`the running server is X; this binary is Y`.** You updated phux and the old one
is still running. Run `phux upgrade`. Your terminals stay open.

**`incompatible protocol`.** The two versions are too far apart to talk. Leave the
server running: everything in it is fine.
[Which one to update, and when](./install-options.md#version-errors).

<a id="attaching"></a>

**`refusing to attach from inside one of this server's own panes`.** You're
already in phux. Press <kbd>Ctrl+A</kbd> then <kbd>s</kbd> to switch sessions.

<a id="networks"></a>

**Another machine or a phone won't connect.**
[From another machine](./remote.md#troubleshooting) and
[Phones](./clients.md#phones) have the usual causes.

<a id="keys-clipboard-and-agents"></a>

## Keys, copying and agents

**A key does nothing.** `phux config keys` lists every key and what it does.

**Escape is slow over ssh.** With `phux` on the far side of an `ssh` login, Escape
waits 50 ms instead of 10, since a link can split an arrow key into Escape and
two letters. A terminal with the kitty keyboard protocol sends its Escape key
whole, so that never waits.

**Copied text doesn't arrive.** Your terminal has to allow programs to set the
clipboard. Look for "OSC 52" in its settings.

<a id="debugging"></a>

**An agent is waiting, but phux doesn't say so.** Check its plugin on
[your agent's page](./agents.md), then start the agent again. To see why phux
thinks what it thinks, name its pane:

```sh
phux agent explain @7
```

## Reporting a bug

Press <kbd>Ctrl+A</kbd> then <kbd>B</kbd>. phux saves a report with its logs and
what's on your screen. If you'd rather leave the screen out, run
`phux report new`.

Read it first, and take out anything private:

```sh
phux report show
```

Then [open an issue](https://github.com/no-phux/phux/issues) and say what you
did, what you expected and what happened. Or ask on
[Discord](https://discord.gg/dUv5rzdHp).

## Looking for something?

- [Server logs](./reference/cli.md#phux-logs)
- [Commands of phux 1.x that are gone](./from-1x.md#commands-that-are-gone)
- <a id="downgrading"></a>[Go back to an older phux](./install-options.md#downgrading)
