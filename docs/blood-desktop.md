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
curl -fsSL --retry 3 https://raw.githubusercontent.com/no-phux/phux/BLOOD/scripts/install.sh | sh -s -- --app --channel blood
```

This installer is the one of the `blood` channel; the one at phux.sh does not know this app yet.
The same command does it when you have phux already. It then moves that phux to the
`blood` channel. Open **Phux Blood** from your applications.

| | Needs |
| --- | --- |
| Mac | Apple silicon, macOS 14.4 or newer |
| Linux | x86_64 or arm64, glibc 2.35 or newer, a Vulkan driver |

On x86_64 it was tried on Debian 12 and 13, Ubuntu 22.04 and 24.04, Fedora 45,
Arch and openSUSE Leap 16.1, on X11 with Mesa's software driver. On arm64 it
was tried on Ubuntu 24.04. Alpine and others with musl do not work. When a
library, a driver or a font is missing, the installer or the app names the
command that installs it.

Type `update` in **Find** and choose **Check for Updates**, or use **Settings › General › Check now**.
If an update is available, choose **Install** and then **Restart to Finish Updating** when prompted.
Your sessions keep running. Checking manually leaves the daily check setting alone.
Choose **Update channel** in General or the Software Update dialog to review a switch.
**Switch and Install** changes the CLI and saves the channel for future updates.
Only **Blood** updates this desktop app. **Stable**, **Next**, and **LTS** leave it in place.
You may need to switch back to Blood to access 2.0 sessions.
From a terminal, `phux update` brings the next version of both. Then quit the app and open it again.
[Install options](./install-options.md) says where the files are and how to remove them.

## What it does

On the left is a list, and your panes are beside it. The list has every
computer, session and pane, also those of other computers.

- **What waits for you** stands above the list: questions of agents,
  agents that are blocked, and approvals, on every computer. Answer a question
  there, or in the notification.
- **Find** does everything. Type a command, a session, or words that stand in a
  pane. An [address](./targets.md) such as `box/@2` or `work:logs` and a `phux://` link go
  there too. In a session with several tabs the panes stand under the name of their tab, and that name
  finds them all. **Copy Address** and **Copy Link to This Pane** in the menu of a pane give you its own.
- **Go back.** Click the tab you are on to return to the tab before it. **Last Tab** in **Find** does the same,
  and `last-tab` under `[keys]` gives it a key.
- **Open a folder** with Phux Blood from the file manager: a new pane starts in it. On Linux, run
  the install line once more if the file manager does not offer the app.
- **Find in This Pane** (Ctrl+Shift+F or Cmd+F, and **Find** in a pane's menu on a phone) looks through all that
  a pane has: every line a terminal still holds, a whole document or conversation, and a whole page of a browser.
  In an agent's own terminal it also finds what stands in its conversation, and shows that there. The command is not
  there for a pane that has no way to be searched.
- **Split and drag.** Drag a pane by its name to another place, also beside a pane of
  another computer.
- **Move to another session.** Choose **Move Pane to Session** or **Move Tab to Session** in Find, then a
  session, or type a name for a new one. What runs goes on.
- **Order and fold.** Drag a session by its name to its place in the list. The arrow before
  the name folds it to one line, which still says when a pane in it asks for you.
- **Move through the list with the keyboard.** Ctrl+Shift+H (Cmd+Shift+B on a Mac) opens the list if it is hidden
  and moves the keyboard into it. The arrows or `j` and `k` move the ring, Enter goes there, and Esc gives the keyboard
  back to your pane. Under `[keys]` the command is `focus-sidebar`, as in the terminal client.
- **Flip an agent between its terminal and a chat.** Start OpenCode in a pane and press **Chat** above it, or
  Ctrl+Alt+J (Cmd+Shift+J on a Mac). It is the same session, live: what you both said, what it does now, its
  questions with their answers, and a field to write in. Below the field stand its agent and model, and **Stop**
  while it works (Ctrl+Alt+. or Cmd+.). Up has your prompts of before. The same button or key goes back, and what
  you had begun to write stays. The button is there once the phux plugin is in OpenCode. An agent that can't be
  shown so has only its terminal, and the key says why.
- **New session from Find.** Type a name that nothing has, and choose **New Session** in the last row.
- **Changes** shows what Git says of the folder of a pane, and whole files. Type to look for a changed file.
- **A dot in the list** marks a pane that printed something since anyone last looked at it, on any device.
  Going there clears it.
- **Close several tabs at once.** Shift-click in the list takes all tabs up to there, and Ctrl-click (Cmd-click on a
  Mac) one more or one less. Closing then closes them all, and asks once when something still runs. Escape or a plain
  click lets them go. With the keyboard, Alt+Shift+Up and Down (Cmd+Shift+Up and Down) do the same.
- **Nothing is lost by closing.** Undo brings a pane back. Closing the app ends
  nothing. After the server started anew, the list shows what did not come back,
  and starts it again when you say so.

The first time, the app starts a phux server when none runs, and opens a shell. If you
had the older desktop app, [your settings come along once](./move-desktop.md). The older app keeps its own.

## Keys

| | Linux | Mac |
| --- | --- | --- |
| Find: commands, sessions, text | Ctrl+Shift+K | Cmd+K |
| Down, up in Find and in lists | Ctrl+N, Ctrl+P (or J, K) | Ctrl+N, Ctrl+P (or J, K) |
| Find in this pane | Ctrl+Shift+F | Cmd+F |
| New pane | Ctrl+Shift+T | Cmd+T |
| New session | Ctrl+Alt+N | Cmd+Shift+N |
| Split right | Ctrl+Shift+D | Cmd+D |
| Split down | Ctrl+Shift+E | Cmd+Shift+D |
| To the pane beside | Ctrl+Alt+arrow | Cmd+Option+arrow |
| This pane alone, and back | Ctrl+Shift+Enter | Cmd+Enter |
| Close the pane | Ctrl+Shift+W | Cmd+W |
| Undo a close or a move | Ctrl+Shift+Z | Cmd+Z |
| Undo, redo in a message | Ctrl+Z, Ctrl+Shift+Z | Cmd+Z, Cmd+Shift+Z |
| What waits for you | Ctrl+Shift+J | Cmd+J |
| Changes | Ctrl+Shift+G | Cmd+Shift+G |
| Speak | Ctrl+Shift+M | Cmd+Shift+M |

All others are under **Keys** (Ctrl+Shift+/ or Cmd+/). There you can change each of
them. The app writes them to `desktop.toml`, beside `config.toml`.

In **Find**, choose **Just TUI** to fade into the terminal interface for the current local
session. Run **Just TUI** again or detach with **Ctrl+A**, then **D**, to return to the
desktop layout. The app supports one **Just TUI** attachment at a time.

## Speak

Press **Ctrl+Shift+M** (Cmd+Shift+M on a Mac), speak, and press it again; or hold it while you speak. You see the
words as they are heard, and the text goes into the pane where you began, also when you went to another pane
meanwhile or that pane is on another computer. phux never presses Return for you.

- In a pane that asks something, the words become your answer on its card, and you send it. An approval always
  takes a key or a button.
- If the pane was closed, asks for a password or lost its connection, your text stays in a card: put it in the pane
  you are in, or copy it.
- **Escape** throws a recording away. **Insert What Was Said Last** in Find brings it back until you quit.

The first time, phux asks to fetch a speech model (697 MB, English). It runs on your computer, and your voice goes
nowhere ([Privacy](./privacy.md)). If you use Hex, phux takes the model that Hex has. On a Mac this needs macOS 15.

## Settings

Press **Ctrl+Shift+,** on Linux or **Cmd+,** on Mac. Choose a section in the
sidebar or click **Search settings** to find a control across sections. When
space is tight, the sections appear as tabs. Scrolling stays in the current section.
**Find** lists the settings too, each with its current value, and Return goes to the one that is marked.
Up and Down move through all four sections. Type the first letter of a setting to jump to it.

| Section | What you can change |
| --- | --- |
| Appearance | Theme, pane material, corner style, motion, and shortcuts |
| `Terminal` | Typography, cursor, input, scrollback, and bell |
| Notifications | System alerts and agent completion |
| General | Updates and release channel, startup, quick terminal, and sleep |

Choose **Color schemes** to preview a palette. **Back to Settings** or Escape returns to the
previous section. To open a selector on its own, use **Find** and search for **Color Schemes**,
**Choose Font**, **Cursor Style**, or **Keys**.

On Mac, `Terminal › Input › Hold a letter` defaults to **Repeat**. Choose **Accent menu**
if you prefer holding a letter to pick an accented character. Quit with **Cmd+Q**
and reopen Phux Blood after changing this setting. It affects only Phux Blood.
macOS Keyboard settings control the repeat delay and speed.

Use **−** and **+** or Left and Right to adjust text size, padding, scrollback, and motion smoothing.
Under **Appearance › Motion smoothing**, choose **Off** for instant movement, **Low** for
short transitions, **Medium** (the default), or **High** for a longer glide.

In `Terminal › Cursor`, choose a block, bar, or underline. Turn on **Rounded corners**
to soften the edges. Cursor movement follows the app by default. Choose a separate
level with **−** or **+** to change just the cursor. Press Enter on **Cursor motion**
to match the app again. **Laser trail** adds a fading streak during movement,
and a beam when the cursor jumps. **Lightning** strikes a bolt instead when it jumps.
Both have the color of your cursor. Click in the preview to try them. Instant cursor
movement and system reduced motion disable both.

Press Enter to open a list or switch an option. In the theme list, use Up and Down
to preview colors, Enter to keep them, or Esc to go back.

## The quick terminal

A small terminal drops down over whatever is in front, on one key, and goes away
on the same key or when you go elsewhere. What runs in it goes on. Choose the
key in **Settings › General › Quick terminal**: Ctrl+` at first, or write another one in
`desktop.toml`:

```toml
quick-key = "ctrl-alt-t"
```

The key you had in the other app is taken over. Phux Blood has to be running, so
with this key it goes on, unseen, when you close it. Start it again to see it, or
use **Quit** to end it.

On Wayland no program can take such a key. Have your desktop run
`phux-blood --quick` on a key of your choice instead. The same key closes the
terminal again. Phux Blood has to be open for it.

- **GNOME:** Settings, **Keyboard**, **View and Customise Shortcuts**, **Custom
  Shortcuts**, **Add Shortcut**. Write `phux-blood --quick` as the command. If
  nothing opens, write the whole path, which `command -v phux-blood` shows.
  GNOME decides where the terminal opens.
- **Sway:** ``bindsym Ctrl+grave exec phux-blood --quick`` in its config.

## Your Lua file

The app loads your [Lua file](./lua.md), and again each time it is saved:

- Actions are in Find, and keys without a mode work, as above. A key of the
  file goes before one the app ships with; the app's own `[keys]` go before
  both.
- Server calls work. An action runs against the server of the pane it was
  started from, also on another computer.
- `pane.send_key`, `session.focus_block` and `session.focus_window` work. A
  floating pane opens as a tab, and closing it brings you back to where you
  were.
- A mistake shows on a card with its file and line. The actions and keys of the
  last good file stay until you mend it.
- An action that fails says why and offers **Run Again**.

## Not there yet

- Under X11 the app does not open without a Vulkan driver. Wayland does without.
- On Linux, no icon in the bar and no start at login.
- `phux://` links go on opening the app that had them, until you choose **Open phux
  Links with Phux Blood** in Find.
- On a Mac the app is young: it is tested there by machines, and by few people.

Something is wrong or missing? `phux doctor`, then
[tell us](https://github.com/no-phux/phux/issues).
