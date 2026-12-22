---
group: help
order: 0
nav: Troubleshooting
---

# Troubleshooting

**Closed a pane by accident?** Run `phux reopen` immediately; exit 1 means nothing is left.

After a server restart, use [recovery](#after-a-crash-or-reboot) instead.

For connection trouble, run `phux doctor` before changing the remote host.

```sh
phux doctor                 # this machine
phux doctor --remote mini   # another host
phux status
phux config check
phux logs --server -f       # --client: terminal UI
```

### What works here

`phux doctor` explains how to fix each failed check. Disabled features
show `–` and don't affect the exit code. See [JSON output](./building.md#host-checklist).

## Reporting a bug

1. Run `phux report new` for versions and logs. To include the screen,
   press <kbd>C-a</kbd> <kbd>B</kbd> instead.
2. Review `phux report show`. **Remove secrets before sharing.**
3. [File an issue](https://github.com/no-phux/phux/issues) with your OS,
   install method, `phux version` output and steps to reproduce the problem.

## The server

**`no server running at ...`.** `phux` or `phux new` starts one; read-only commands like `ls` and `snapshot` do not.

**The server didn't start.** The log names the cause: usually config doesn't parse (`phux config check`), or a network listener is set without `[policy] mode`; see [Who can connect](./remote.md#who-can-connect).

**The server keeps restarting.** `phux doctor` reports crash-looping and names the log. `phux service reconcile` fixes an old service unit without stopping anything.

**My sessions are gone.** Check the `instance` line in `phux doctor`.
Development builds use the `dev` profile unless you set `PHUX_PROFILE`.
If the profile is correct, see [recovery](#after-a-crash-or-reboot).

## Versions

**`this phux is older than the server`**, or `incompatible protocol: client
offered X, server requires Y` with a higher Y. The server was updated and this
program was not. Nothing is wrong with the server; leave it running.

1. Update phux here: `phux update`, or your package manager.
2. Start the program that complained again: it keeps the version it started with.

**`the server is older than this phux`.** Everything in it keeps running, and the
phux that started it can still open it. It changes version only when it
restarts, which ends what runs in it, so finish there first.

**`the running server is X; this binary is Y`.** Run `phux upgrade`; panes survive.

**Update fails with `new binary failed validation` and an `extends layer ... No such file or directory`.** Fix the missing `extends` path, run `phux config check`, and retry.

## Attaching

**Attaching needs a terminal on stdin or stdout.** Use headless commands in [Scripting](./scripting.md).

**`refusing to attach from inside one of this server's own panes`.** Switch with <kbd>C-a</kbd> <kbd>s</kbd>, or set `PHUX_ALLOW_NESTED=1`.

**Remote attach fails.** See [Remote machines](./remote.md#troubleshooting).

## Networks

**A VPN other than Tailscale.** Set `PHUX_OVERLAY_ADDRS` to this machine's VPN address, replacing Tailscale discovery; an empty or invalid list disables it. Example: default profile with [`paired` mode and automatic listeners](./remote.md#who-can-connect).

With a `phux service install` unit, run `systemctl --user edit phux.service` and add `Environment=PHUX_OVERLAY_ADDRS=100.92.1.7` under `[Service]` (use your address both places). **Save your work: restarting ends running jobs.** From outside phux:

```sh
phux server restart
PHUX_OVERLAY_ADDRS=100.92.1.7 phux pair
```

**A paired device keeps reconnecting.** `remote-replies` in `phux doctor` means this machine has no route back. Check `route -n get ADDR` (macOS) or `ip route get ADDR` (Linux) and fix it.

**A phone will not pair.** It must share the link's network with one VPN or DNS profile active. On iOS, allow Local Network; otherwise use a [relay](./remote.md#relays).

## Keys, clipboard, and agents

**Keys do nothing.** `phux config check` reports bindings that don't parse; `phux config keys` prints bindings in effect. See [Key bindings](./keys.md).

**Copy doesn't reach the clipboard.** It uses OSC 52; allow it in your terminal.

**A remote program can't open a browser.** Try `phux open-url https://phux.sh` in the pane; if it works, set `browser-shim = true` under `[defaults]` on the host, run `phux upgrade`, and open a new pane. [Opening links](./ssh.md#opening-links) lists clients that accept the prompt.

**A pane lacks an SSH login variable.** Set it under `[defaults.env]`, run `phux upgrade`, and open a new pane; existing shells keep their environment. Precedence: `--env`, `[defaults.env]`, server environment, platform default.

**An agent's state is wrong.** See [Debugging](#debugging); override screen rules in `~/.config/phux/agent-rules/`.

## Debugging

```sh
phux agent explain @7                                # why this state
phux agent explain --file screen.txt --kind claude   # test rules on a saved screen
phux watch --json @7
phux agent log @7
```

## Lag

```sh
phux perf --watch 1
phux perf trace --seconds 5  # open in https://ui.perfetto.dev
```

Before blaming the network, see whether time goes to input, output, or a slow client. MCP: `phux_perf` and `phux_perf_trace`.

## Shares

**`stale_revision`.** The file changed since `base_rev`. Re-read, reconcile, and retry with the new revision.

**`forbidden`.** The path is excluded (`.git`, `.env`, `node_modules`, `.venv`, `target`, configured `excludes`, including case-folded spellings), `--if-absent` hit an existing name, the file is a symlink, fifo, or has multiple names, or restore targets an existing path.

**`cursor_expired`.** Your cursor fell outside the retained journal. List the share again, then [resume the change feed](./share.md#change-feed) with `--after` set to `oldest`.

**`not_yet_available`.** Remote `pull` and `push` cannot transfer files yet; use [upload or download](./remote.md#moving-files) given host access.

**`too_large`.** A size or write rate exceeded its cap; the message names the limit. Raise the matching `[share]` key or write less. The file ceiling is fixed. Removing past the bulk-delete rail waits for `phux share confirm ID`.

## After a crash or reboot

If panes remain stopped, find the session with `phux ls`, review `phux restore --dry-run work`, then run `phux restore work` to relaunch [eligible programs](./concepts.md#after-a-restart); omit the session name for all.

A pane marked **lost** may still run a process phux no longer controls; no command recovers it. Do not kill a guessed PID or edit the store; save `phux ls --json`, the error, and logs, then report it.

## Downgrading

An older phux refuses a newer store with `org store schema version N is newer than this binary reads (M)`. Before installing an older release:

1. `phux archive export -o sessions.json`
2. `phux kill --server`
3. Back up the state directory's `org/` and `work/` folders.

Never move `org/` or `work/` aside to start empty: the server loses track of every pane. `work/` migrates on first open, breaking older binaries.
