---
group: customize
order: 0.6
nav: Phux Blood
---

# Phux Blood, the new desktop app

A new desktop app for phux, for Linux and for a Mac. It is written in Blood, and
comes on the `blood` channel. It shows the same sessions as the `phux` command
and as the older desktop app, Phux, and you can have both.

## Install

```sh
curl -fsSL https://phux.sh/install | sh -s -- --app --channel blood
```

The same command does it when you have phux already. It then moves that phux to the
`blood` channel. Open **Phux Blood** from your applications.

| | Needs |
| --- | --- |
| Mac | Apple silicon, macOS 14.4 or newer |
| Linux | x86_64 or arm64, Ubuntu 24.04 or as new (glibc 2.39), a Vulkan driver |

`phux update` brings the next version of both. Then quit the app and open it again.
[Install options](./install-options.md) says where the files are and how to remove them.

## What it does

One window has a list on the left and your panes beside it. The list has every
computer, session and pane, also those of other computers.

- **What waits for you** stands above the list: questions of agents, on every
  computer. Answer there, or in the notification.
- **Find** does everything. Type a command, a session, or words that stand in a
  pane.
- **Split and drag.** Drag a pane by its name to another place, also beside a pane of
  another computer.
- **Changes** shows what Git says of the folder of a pane, and whole files.
- **Nothing is lost by closing.** Undo brings a pane back. A window that closes ends
  nothing. After the server started anew, the list shows what did not come back,
  and starts it again when you say so.

The first time, the app starts a phux server when none runs, and opens a shell. If you
had the older desktop app, your settings come along once. The older app keeps its own.

## Ten keys

| | Linux | Mac |
| --- | --- | --- |
| Find: commands, sessions, text | Ctrl+Shift+K | Cmd+K |
| New pane | Ctrl+Shift+T | Cmd+T |
| Split right | Ctrl+Shift+D | Cmd+D |
| Split down | Ctrl+Shift+E | Cmd+Shift+D |
| To the pane beside | Ctrl+Alt+arrow | Cmd+Option+arrow |
| This pane alone, and back | Ctrl+Shift+Enter | Cmd+Enter |
| Close the pane | Ctrl+Shift+W | Cmd+W |
| Undo a close or a move | Ctrl+Shift+Z | Cmd+Z |
| What waits for you | Ctrl+Shift+J | Cmd+J |
| Changes | Ctrl+Shift+G | Cmd+Shift+G |

All others are under **Keys** (Ctrl+Shift+/ or Cmd+/). There you can change each of
them. The app writes them to `desktop.toml`, beside `config.toml`.

## Not there yet

- On Linux, a middle click does not paste what is selected.
- On X11 the window is drawn at 100 %. Wayland follows the scale of your screen.
- Under X11 no window opens without a Vulkan driver. Wayland does without.
- No quick terminal on a key of the whole system.
- No menu bar icon, and no start at login.
- `phux://` links go on opening the app that had them, until you choose **Open phux
  Links with Phux Blood** in Find.
- On a Mac the app is young: it is tested there by machines, and by few people.

Something is wrong or missing? `phux doctor`, then
[tell us](https://github.com/no-phux/phux/issues).
