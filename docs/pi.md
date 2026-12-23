---
group: agents
order: 4
---

# Pi

Run Pi in phux and it keeps going when you close the terminal, it knows about
your other agents, and it starts on their messages by itself.

![Two Pi sessions in the phux desktop app. The one in api is fixing tests. The sidebar shows the one in web with a check mark, because it is done.](./assets/pi.webp)
*Pi works in api. The one in web is done.*

## Set it up

[Install phux](./install.md) first. Then add the extension, once:

```sh
pi install npm:@phux/pi
```

Go to a project and start Pi in a phux session:

```sh
phux new api -- pi
```

If a Pi was already open, start a new one so it loads the extension.

## See that it worked

Type `/phux-status` in Pi. It tells you which phux pane it's using, or that it
hasn't picked one yet. Either is fine: the extension is there.

Then send a message from another terminal and watch Pi answer it. First find its
pane:

```sh
phux ls -l api
```

If that says `@1`:

```sh
phux mail send @1 -t hello -m 'Say hi if you can read this.'
```

Pi starts on it without you touching its keyboard.

**No `/phux-status`?** Run `pi list` and look for `@phux/pi`, then quit Pi and
start it again.

## What you get

- **Mail that wakes it up.** Another agent can hand Pi a job while it sits idle.
- **Panes for Pi.** Try "Start the dev server in a new phux pane and tell me
  when it's ready." You both see the same pane.
- **A sense of the room.** Pi knows which other agents are open and what
  they're doing, so you can say "ask the one in web".

## Good to know

- Pi runs commands without asking first, so you won't see it marked
  `needs you` the way some agents are.
- The list of other agents is added to each message you send. Start Pi with
  `PHUX_CONTEXT_AWARENESS=0` to leave it out.
- To let your phone show the conversation, Pi passes it to the phux server on
  your computer. `PHUX_AGENT_TRANSCRIPT=0` turns that off.
- To remove it: `pi remove npm:@phux/pi`.

## Next

Give Pi a colleague: [agents working together](./agent-quickstart.md).
