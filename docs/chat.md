---
group: connect
order: 4
nav: Chat
---

# Chat

A chat is a pane that keeps what is said in it. You, your agents and the people
you invite read the same words in the same order.

On the `blood` channel; not in a numbered release yet.

```sh
phux chat new plan              # beside this pane; elsewhere a session of its own
phux chat invite plan Ana       # a link for one person
phux chat add plan @12          # the agent in pane @12
```

To say something, type it below the text and press Enter. Shift+Enter begins a new line, in the
terminal too where it tells phux of Shift. From a script:

```sh
phux chat send plan -m "tests pass on main"
phux chat read plan             # the newest
phux chat read plan --wait      # until somebody says something
```

`--json` numbers the lines. `read --after N` gives all that came after line N, so
a script that keeps the last number misses nothing and reads nothing twice.

A chat is moved, renamed, closed and brought back as any pane. What was said is
on disk before anybody reads it, and is there after a restart and an upgrade.

## Somebody else

`invite` prints a link. Send it to that person alone. They run:

```sh
phux chat join 'https://phux.sh/connect?…'
```

They see this chat, and the name of the session that it is in. They see nothing
else of your computer, and have no terminal on it.

- The link works once, for ten minutes. Whoever came in stays for a year, or
  until the chat is closed.
- Their words are by `Ana (guest)`. They can't choose another name.
- They can't add agents, invite others, or close the chat.
- `phux pair ls` lists your guests. `phux pair revoke ID` puts one out at once.

With `--browser` they need no phux, only a browser:

```sh
phux chat invite plan Ana --browser --host box.tail12.ts.net:443
```

The link opens once, within ten minutes, in one tab. In that tab they can come back for
a day at most. The browser has to trust the certificate at that address;
[Web pages](./browser.md) says how to get one.

Your computer has to be reachable for them, as for
[any other device](./remote.md). On theirs, `phux attach plan` opens the chat
again, and `phux chat send plan/@7` says something in it, where `@7` is its number.

## Agents

An agent that you add gets what the others say from then on, as
[mail](./agent-reference.md#mail-and-path-claims) from the chat. It never gets
its own words, or what was said before. To answer, it sends mail to the number
that the letter came from, or uses `phux chat send`:

```sh
phux mail send @7 -t chat -m "merged"
```

The letter names who said it, and every line of theirs is set in under that name.
Only a pane that an agent can run in is added: nobody reads mail in another chat
or a document.

Only you add agents. What a guest says reaches the agents that you added, as a
colleague's words and not as yours. An agent may still act on them, so add one
only where you trust the people.

`phux chat remove plan @12` takes an agent out. A device of yours adds one only
where it may type itself. An older phux did not check that, so an agent that was
added there from outside a pane is out after the update, and the chat says so.
Add it again.

## What is not there any more

The conversations of phux 1.x were mail, and had an agent's program started for
them. What was said in them stays in your mail: `phux mail read --all`. Its files
in `chats/` are not touched.
