---
group: help
order: 0
nav: Troubleshooting
---

# Troubleshooting

**Closed a pane by accident?** Run `phux reopen` immediately. Apps with
Undo Close keep the most recently closed pane, tab or session available
for a limited time. Exit 1 means there is nothing left to reopen. After
a server restart, use [recovery](#after-a-crash-or-reboot) instead.

For connection problems, start with `phux doctor`. Check the local server
before changing the remote host.

```sh
phux doctor                 # this machine
phux doctor --remote mini   # another host, with each fix as a command to run there
phux status                 # pid, uptime, protocol, clients
phux config check           # is the config valid
phux logs --server -f       # follow the server log; --client for the terminal UI
```

[File locations](./reference/files.md) lists every log and state path.

### What works here

After its checks, doctor prints a checklist (agent status, notifications,
remote reach, file transfer, restore, the agent skill), each with a reason
and a fix. A capability that is off is marked `–`, not as a failure, and
the checklist never changes doctor's exit code. Clients read the same list; its JSON is in
[Host checklist](./building.md#host-checklist).

## Reporting a bug

<kbd>C-a</kbd> <kbd>B</kbd> in the terminal UI writes a report with
versions, logs, and the screen to the state directory. `phux report new`
writes one without the screen; `phux report show` prints the newest.
`phux version` prints client and server versions. In the desktop app, use
**Copy diagnostics** in Settings.

**A report can contain secrets** from your panes. Read it and remove
anything private before you share it. Then file
[an issue](https://github.com/no-phux/phux/issues) with your OS, versions,
install method, and steps.

## The server

**`no server running at ...`.** `phux` or `phux new` starts one; read-only
commands such as `ls` and `snapshot` do not.

**The server didn't start.** The error names the server log. Usually the
config does not parse (`phux config check`), or a network listener is set
while `[policy] mode` is unset; see [Who can connect](./remote.md#who-can-connect).

**The server keeps restarting.** `phux doctor` reports it as crash-looping
and names the log. If it warns about an old service unit,
`phux service reconcile` fixes the unit without stopping anything.

**My sessions are gone.** Check you reach the right server: a binary run
from a checkout uses the `dev` profile, and `PHUX_PROFILE` picks another.
`phux doctor` warns on its `instance` line. Otherwise see
[After a crash or reboot](#after-a-crash-or-reboot).

## Versions

**`incompatible protocol: client offered X, server requires Y`.** An older
server is still running after an update. `phux doctor` names its socket and
PID (if it names none, `lsof -nP /path/to/phux.sock` shows the owner).
Check it with `ps -p PID -o pid=,args=`, stop that PID with `kill PID`,
then run `phux server --ensure`. Never kill by name or port; other profiles
may be running. Stopping the server ends its panes' programs.

**`the running server is X; this binary is Y`.** Run `phux upgrade`. Panes
survive.

**Update fails with `new binary failed validation` and an `extends layer
... No such file or directory`.** The upgrade checks your config first. Fix
the missing path in `extends`, run `phux config check`, and retry.

## Attaching

**Attaching says it needs a terminal, and stdin or stdout isn't one.** Use
the headless commands in [Scripting](./scripting.md).

**`refusing to attach from inside one of this server's own panes`.** Switch
with <kbd>C-a</kbd> <kbd>s</kbd>, or set `PHUX_ALLOW_NESTED=1` to nest.

**Remote attach fails.** See [Remote machines](./remote.md#troubleshooting).

## Networks

**A VPN other than Tailscale.** Set `PHUX_OVERLAY_ADDRS` to this machine's
VPN address. It replaces Tailscale discovery; an empty or invalid list
disables discovery. This example uses the default profile with
[`paired` mode and automatic listeners](./remote.md#who-can-connect).

For a systemd unit installed by `phux service install`, run
`systemctl --user edit phux.service` and add
`Environment=PHUX_OVERLAY_ADDRS=100.92.1.7` under `[Service]`. Use your
address in both places. **Save your work: restarting ends running jobs.**
From outside phux:

```sh
phux server restart
PHUX_OVERLAY_ADDRS=100.92.1.7 phux pair
```

**A paired device keeps reconnecting.** If `phux doctor` warns
`remote-replies`, this machine has no route back to the device. Check with
`route -n get ADDR` (macOS) or `ip route get ADDR` (Linux) and fix the
route.

**A phone will not pair.** It must share the network in the link, with one
VPN or DNS profile active. On iOS, allow Local Network for the app in
Settings. Otherwise pair through a
[relay](./remote.md#relays).

## Keys, clipboard, and agents

**Keys do nothing.** `phux config check` reports bindings that don't parse;
`phux config keys` prints the bindings in effect. See
[Key bindings](./keys.md).

**Copy doesn't reach the clipboard.** Copy uses OSC 52; allow it in your
terminal.

**A remote program can't open a browser.** Try `phux open-url https://phux.sh`
in the pane. If that works, set `browser-shim = true` under `[defaults]`
on the host, run `phux upgrade` and open a new pane. See
[Opening links](./ssh.md#opening-links) for which clients can accept the prompt.

**A pane lacks a variable an SSH login has.** Set it under `[defaults.env]`,
run `phux upgrade` and open a new pane. Existing shells keep their environment.
Precedence, highest first: `--env` at spawn, `[defaults.env]`, the server's
environment, then `/etc/environment` on Linux or the user's `TMPDIR` on macOS.

**An agent's state is wrong.** See [Debugging](#debugging). Override screen
rules in `~/.config/phux/agent-rules/`.

## Debugging

```sh
phux agent explain @7                                # which evidence decided the state
phux agent explain --file screen.txt --kind claude   # test rules on a saved screen
phux watch --json @7                                 # events as they arrive
phux agent log @7                                    # an agent session's events
```

## Lag

```sh
phux perf --watch 1          # server timings every second
phux perf trace --seconds 5  # a trace to open in https://ui.perfetto.dev
```

See whether time goes to input, program output, or a slow client before
blaming the network. MCP clients get the same from `phux_perf` and
`phux_perf_trace`.

## Shares

**`stale_revision`.** The file's revision differs from the `base_rev` you
sent. Read the file again, reconcile your changes, and retry with the
revision from that read.

**`forbidden`.** The path is excluded (`.git`, `.env`, `node_modules`,
`.venv`, `target`, and the configured `excludes`, including case-folded
and HFS+ spellings), the write used `--if-absent` on a name that exists,
or the file is a symlink, a fifo, or has more than one name. `phux share
ls` still lists an excluded name. A restore also returns `forbidden` when
the path already exists.

**`cursor_expired`.** Your position falls outside the retained journal.
List the share again, then [resume the change feed](./share.md#change-feed)
with `--after` set to the error's `oldest` value.

**`not_yet_available`.** Remote `pull` and `push` cannot transfer files in
this build. Use [upload or download](./remote.md#moving-files) if you
already have access to the host.

**`too_large`.** The chunk, the file, the share, or the credential's
write rate is over its cap. The message names the limit (`file limit is
N bytes`, `share limit is N bytes`, or `write rate limit is N bytes per
Ss`). Raise the matching `[share]` key or write less. The file ceiling
stays 8 MiB. A removal past the bulk-delete rail does not return
`too_large`; it waits until `phux share confirm ID`.

## After a crash or reboot

If panes remain stopped, find the session with `phux ls`. For a session
named `work`, review `phux restore --dry-run work`, then run `phux restore work`
to relaunch [eligible programs](./concepts.md#after-a-restart) in that session.
Omitting the session name targets all sessions.

A pane shown as **lost** may still have a running process that phux no
longer controls. No command recovers it. Do not kill a guessed PID or edit
the store; save `phux ls --json`, the error, and the logs, and file a
report.

## Downgrading

An older phux refuses a newer store with `org store schema version N is
newer than this binary reads (M)`. Before installing an older release:

1. `phux archive export -o sessions.json`
2. `phux kill --server`
3. Back up the state directory's `org/` and `work/` folders.

Never move `org/` or `work/` aside to start empty: the server loses track of
every pane. The `work/` store migrates forward on first open and an older
binary then refuses it.
