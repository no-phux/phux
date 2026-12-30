# phux on a phone

[Pair an iPhone](./ios/docs/connect.md) · [Set up Android](./android/README.md)

No computer yet? Tap **Look around first** for a demo computer with sample
agents. Nothing connects or is saved; **Exit demo** goes back to pairing.

Open **Sessions** and tap a pane. Swipe between panes in a split, or choose
one by name in **Pane actions**. Tap a session name to fold its tabs.

## What works

| To… | On your phone |
| --- | --- |
| Copy text | Hold to select, then copy. |
| Paste | Tap **Paste** on the key bar. This returns to live output and uses bracketed paste if the program requested it. |
| Move the cursor | Drag the arrow pad. Hold it off center to repeat. |
| Read an agent as a chat | Tap the chat bubble at the top of a Claude or Codex pane. **Reply** opens the composer; the terminal symbol goes back. |
| Answer an agent | Open **Inbox**. If delivery fails or is uncertain, your draft stays there. Check the pane before resending. |
| Reopen a closed tab | Tap **Undo** before it expires. Leaving the app ends the closed panes. |
| Recover a connection | Let the app retry. After a server restart, use **Restore** if the panes don't reopen. |

### Write a longer message on iPhone

Tap the pencil or open the composer in **Pane actions**. Return adds a line;
the up arrow sends. A draft with line breaks asks for confirmation. The composer keeps
your draft if it can't confirm delivery. Use direct input for panes on other
servers.

### Start an agent by voice

On iPhone, choose **Settings → Action Button → Shortcut → Phux → Talk to Phux**.
By default, your request starts Claude Code in a new session in the last
folder you used on the default host.

Pick a host and folder in the sheet, set them in the shortcut, or say them:
“On powerhouse in tennis, add a login screen.” The app only recognizes names
from your hosts and folders. Choose an existing session to dictate there instead.

If the host isn't connected yet, your request waits up to 30 seconds. If the agent
can't start, the sheet opens again with your words and the reason. Closing the app
loses a waiting request.

## Preview the phone on a computer

Start a [development server](./DEVELOP.md) on a temporary socket.
Substitute that socket below. Keep the preview off your installed server.

```sh
cd clients/rune
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --phone --socket /tmp/phux-test/s
```

Add `--snap phone.png --at 3 --size 393x852` to save a frame. The preview
draws its own keyboard. Test native input and device services in the
[iOS](./ios/README.md) or [Android](./android/README.md) app.

## Stand-ins and next steps

[Platform limits and device checks](./MOBILE_GAPS.md) · [Native OpenCode sessions](./OPENCODE_NATIVE.md)
