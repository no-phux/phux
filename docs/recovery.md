---
group: more
order: 2
nav: After a restart
---

# After a restart

A reboot ends the programs in your terminals. phux brings back your sessions,
tabs and panes, and can start some of the programs again.

After a restart, see what came back and start what phux knows how to start:

```sh
phux ls
phux restore
```

To check before you reboot what would come back:

```sh
phux doctor --reboot
```

To have the server itself start at login, run `phux service install`.

## Before a reboot

Run `phux doctor --reboot` **before** stopping the server. Unlike
`phux restore --dry-run`, it includes running local panes. It checks service
supervision, automatic startup and the server's relaunch policy, and never
starts a process in a pane. `--json` gives a verdict, resource keys, live
pane ids, actions and issues without printing the commands or conversation
ids. Exit 1 means the check could not verify recovery or something needs
attention.

Save buffers, finish jobs and checkpoint agent conversations: a fresh shell
cannot recover a running job. Review refused commands individually and rerun
the check after changes. Without a valid server plan, the check fails.

The check covers local launch recipes. Verify credentials, external session
files and remote access separately. Before rebooting a remote machine,
arrange disk unlock and login access, especially on a Mac with FileVault.

## What starts again

The next server restores sessions, tabs, panes and working directories.
By default it relaunches programs under the rules below. With
[`restore.on-start`](./reference/config.md) off, a reboot leaves panes
stopped, but `phux server restart` still runs `phux restore`. For stopped panes:

```sh
phux restore       # relaunch eligible panes in all sessions
phux relaunch @4   # start one pane again
phux rm @4         # forget it instead
```

In the desktop app and on a phone, such a pane says that it ended in a restart, and
**Start Again** runs its program in place.

`phux restore` never replays an agent's one-shot task, and never types into
a program. It starts your default shell, another shell listed in
`/etc/shells` that a pane was started as, enabled agent integrations, a
trusted OSC 7577 resume, and legacy `[[restore.program]]` resumes. Any other
saved command is refused until you review its exact recipe and type yes:
`phux relaunch ^KEY --approve-raw`, with the key `phux restore`
prints ([why](./organization.md#restore-and-executable-authority)). To also
resume programs that report
[OSC 7577](./program-protocol.md#program-resume-osc-7577) (or, for older
programs, a legacy resume token):

```toml
[restore]
program-resume = true

[[restore.trust]]
command = "nvim"

[[restore.program]]
app = "nvim"
command = ["nvim", "-S", "${PHUX_RESUME_TOKEN}"]
```

`program-resume` is off unless you turn it on. `[[restore.trust]]` lists the
programs a verified OSC 7577 report may start; nothing is listed for you.
`phux restore --dry-run` prints each escaped command before anything runs.
The legacy `[[restore.program]]` entry is only for OSC 7501 `resume=`.

`phux service install` runs the server under launchd or systemd (with
linger on Linux), so it starts at login and after a reboot.

## Open questions

A question of `phux ask` ends with the program in its pane, so a reboot or
`phux server restart` drops it. `phux upgrade` and `phux update` keep it.

When the pane starts again, it shows a line with the id of the question that
was open and unanswered, and lists mark the pane as one that rang. The agent
has to ask again: `phux ask --wait` exits 1 and says that nobody answered,
and `phux ask --result ID TARGET` says that the question ended. An answer
that nobody read is lost too. phux stores the ids of the questions, not what was
asked or answered.

## Coming from phux 1.x

The first time a 2.0 server starts, it reads the sessions of phux 1.x and
begins with their names, tabs, splits and folders. It changes nothing of
1.x, and does this once: what you close in 2.0 does not come back.

```text
1.x store ──read a copy──▶ 2.0 store (new)
1.x server, if it runs: its programs stay in it
```

Shells start in their folders. Everything else waits for Enter, since it may
still run in the old server: its tile says so for as long as it does. Panes on
other computers, documents and pages stay behind.

If nothing came, or you want them again, stop the 2.0 server and run
`phux server restore --from-1x`. It puts the sessions of 1.x in the place of
those in 2.0, and keeps the store it replaces beside the new one.

What you make in 1.x after that is not in 2.0. While the old server runs, each
`phux update` that installs something names such tabs, with a command that opens
a shell in the same folder in 2.0 and changes nothing else there. A pane that you
split off in a tab that came along is not named, nor is a tab with only a page or
a document.

`phux` says what came along, or why nothing did, and
`came_along` in `phux status --json` keeps it. While the old server runs, look
at it with `phux --socket OLD attach` and end it with
`phux --socket OLD server stop`; `phux` prints both with its path. Only the
server on the usual socket takes anything over.

Both can run at once, and then the old one keeps the ports on which other
devices reach it, also while it restarts. The 2.0 server takes a port once it
was free for half a minute after the old one was stopped, or for three minutes
after it broke down: a service may start it again. Until then it listens two ports further on the same
address: 8790 instead of 8788. The same devices are let in there and nobody
else, and `phux status` names it. phux 2.0 on another device looks there by
itself. A firewall that lets the first port through has to
let that one through too, or your phone sees phux 1.x alone. Relays and iroh
lead to phux 1.x until it is gone.

To go back to phux 1.x, run `phux update --channel stable --version v0.194.0`: your 1.x sessions are as you
left them, and what you make in 2.0 stays in 2.0. Programs run on in the old
server while it runs; after that you get new shells in the same folders.
If your other devices are to reach 1.x after the old server has ended, run
`phux server stop` before you go back. It ends what runs in 2.0. Else the 2.0
server goes on and keeps the ports.
`phux update` brings you to 2.0 again. `phux update --rollback` undoes only
the last update, so after a second one it leads to another 2.0.

Plugins of agents and the old Phux app may know only 1.x. `phux update` and
`phux doctor` name each such one here, with the command that updates it.

## A pane marked lost

Its program may still be running, but phux no longer controls it, and no command
gets it back. Don't kill a process you're only guessing at, and don't edit
phux's files. Save `phux ls --json` and the logs, then
[report it](./troubleshooting.md#reporting-a-bug).

## Kept scrollback

```toml
[restore]
scrollback = 2000                        # lines per pane, at most 10000; 0 is off
scrollback-exclude = ["secrets", "psql"] # session, pane, or program names
```

A pane that starts again then has its last lines in its history, above a
`-- before the restart, … --` divider. A crash loses the last few seconds of
output, and only the main screen is kept, never a full-screen program's.
Read [what is on disk](./security.md#kept-scrollback) before turning it on.
Run `phux upgrade` to apply the change without closing panes.
