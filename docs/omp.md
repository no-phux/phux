---
group: agents
order: 5
---

# Oh My Pi

Run Oh My Pi in phux and it keeps going when you close the terminal, it can open
panes of its own, and it starts on messages from your other agents by itself.

![Two Oh My Pi sessions in the phux desktop app. The one in api is fixing tests. The sidebar shows the one in web with a check mark, because it is done.](./assets/omp.webp)
*Oh My Pi works in api. The one in web is done.*

## Set it up

[Install phux](./install.md) first. Then add the plugin, once:

```sh
omp plugin install @phux/omp
```

Go to a project and start it in a phux session:

```sh
phux new api -- omp
```

If one was already open, start a new one so it loads the plugin.

## See that it worked

Type `/phux-status`. It names the pane it's running in and says whether it can
reach phux.

Then send it a message from another terminal and watch it answer. First find its
pane:

```sh
phux ls -l api
```

If that says `@1`:

```sh
phux mail send @1 -t hello -m 'Say hi if you can read this.'
```

It starts on that without you touching its keyboard.

**No `/phux-status`?** Run `omp plugin list` and look for `@phux/omp`, then quit
and start it again.

## What you get

- **Mail that wakes it up.** Another agent can hand it a job while it sits idle.
- **Panes of its own.** Try "Start the dev server in a new phux pane and tell me
  when it's ready." You both see the same pane.
- **It keeps its place.** Close the terminal, come back with `phux attach api`,
  and it's where you left it.

## Good to know

- phux doesn't notice yet when Oh My Pi asks you something; it still says
  `1 running`. Look in on it now and then.
- To get a newer version: `omp plugin upgrade @phux/omp`.
- To remove it: `omp plugin uninstall @phux/omp`.

## Next

Give it a colleague: [agents working together](./agent-quickstart.md).
