---
group: everyday
order: 4
nav: Desktop and phone
---

# Desktop and phone

See every terminal and agent in one app at your desk, and answer the ones that
need you from your phone. Both show the same sessions as the `phux` command.

![The phux desktop app. The sidebar lists sessions and marks the agent that needs you.](./assets/claude-code.webp)
*The desktop app. The agent in web is waiting for an answer.*

<a id="phux-rune"></a>

## Desktop

[Install the app](./install.md#desktop-app) on macOS or Linux and open it. Your
sessions are already in the sidebar.

Press <kbd>⌘I</kbd> on macOS or <kbd>Ctrl+Shift+I</kbd> on Linux to open the
Inbox. Every agent that's waiting for you is there; pick one to go to it.
**Clear** hides a question without answering it. An answer waits 1.5 seconds
before it's sent, so you can press <kbd>Esc</kbd> or **Undo** to take it back.
A finished Claude shows its last reply and how many files changed in its
working directory, for example `1 file changed +1 −1`.

Quit the app whenever you like. Your programs keep running.

## Phones

The phone apps are in beta: [get the iPhone app](https://phux.sh/download/ios),
or ask for an Android test build.

1. In the desktop app, open the command palette and choose **Pair a Phone**. If
   it asks to allow phones to connect, that's this computer opening up to your
   own devices.
2. Scan the code with the phone. Treat the code like a password.
3. Open a session. Your agent is right where you left it.

No desktop app? Run this and scan what it prints:

```sh
phux pair --enable --qr
```

When an agent has a question, it shows above the terminal. Some agents give you
answers to tap; a tap sends it right away. For the rest, type.

**The phone can't connect?** It has to be able to reach your computer. The easy
way is to have both on [Tailscale](https://docs.phux.sh/tailscale). Without it, run
`phux pair --iroh` and scan that code; it finds its own way through. While phux
1.x and 2.0 run side by side, a firewall has to let the phone through to the port
two further on as well. On iPhone,
allow Local Network when it asks.

**It says "Outcome unknown" after you answered?** The connection dropped halfway.
Read the terminal before you answer again.

**Lost the phone?** Run `phux pair ls` to find it and `phux pair revoke` with its
ID to shut it out.

<a id="terminal-ui"></a>

## In a terminal

That's plain `phux`, and it works over ssh as well.
[Your first session](./getting-started.md) shows you round.

## Next

Something not working? [When something breaks](./troubleshooting.md).

## Looking for something?

- <a id="which-client"></a>[Several screens on one session](./client-options.md#several-screens-at-once)
- <a id="native-terminal-windows"></a>[One pane per terminal window](./client-options.md#native-terminal-windows)
- <a id="terminal-browser"></a>[A web browser in a pane](./client-options.md#terminal-browser)
- <a id="two-hosts-in-one-app-window"></a>[Two machines side by side in the app](./client-options.md#two-hosts-in-one-app-window)
- <a id="browser"></a>[phux in a web page](./client-options.md#browser)
- <a id="host-colours"></a>[Colours for your machines](./client-options.md#host-colours)
  <a id="host-themes"></a>
- <a id="pane-icons"></a>[Icons for your panes](./client-options.md#pane-icons)
- <a id="your-own"></a>[Put a terminal in your own app](./embedding.md)
