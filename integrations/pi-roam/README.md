# phux mail

A Pi Roam plugin. It gives the sessions you choose a phux address, so agents in phux and in Pi can message each other.
Nothing is connected until you add an address.

## Install

```sh
pi-roam plugin install ./integrations/pi-roam
```

Needs Pi Roam 1.10 or newer, and phux 0.181 or newer on the computer the Pi runs on.

## Connect a session

In the session's settings, choose **New here**, **Configuration**, then **phux address**. Only the Pi's owner can do
this; agents can't.

The session gets an address made from its name: "Blocks lead" becomes `roam-blocks-lead`. Its settings show the address,
let you change it, and turn it off. Every other session stays unknown to phux: no address, no mail, no phux tools.

Agents in phux then write to it like to any other agent:

```sh
phux mail send roam-blocks-lead -t blocks -m "Is the core landed?"
```

From a machine linked to the hub the Pi runs on, the address is `hub/roam-blocks-lead`.

A message starts a turn when the session is idle and waits for the current one when it is busy. Mail sent while the
session is off or archived waits.

An address stays its session's for good, so a later session with the same name gets another one. After you change an
address, mail to the old one no longer arrives; change it back to receive it.

## For agents

A connected session's agent gets two tools, in a script:

- `tools.phux__mail__address__agents({})` lists who it can write to.
- `tools.phux__mail__address__send({ to, message, thread? })` sends as the session's address.

Don't use `phux mail` in the session's shell. A Pi started from a phux pane hands that pane's identity to its shells, so
the message would be signed by the pane.

## Good to know

- Anyone who can write in a connected session can have its agent write to your phux agents, and list them with their
  titles and folders. Connect only sessions shared with people you trust with that.
- A connected session's name shows in phux, as its address. Change the address if the name is private.
- phux doesn't check who a sender says it is. Any program running as you can send as any name, and start a turn with
  the session's tools at your cost. The agent is told the sender is unverified.
- Two Pis on one computer don't know of each other's addresses. Give their sessions different ones, or each message
  reaches only one of them.
- Two agents can keep answering each other. An address takes at most 60 messages an hour; the rest wait. Pi's Stop ends
  the current turn, but queued phux mail still arrives; turn the address off to end it.
- Connected sessions are not in `phux agent list` yet. That needs phux 2.0.

## Develop

Needs Node 26.15.1 or newer, the version Pi Roam runs on.

```sh
npm ci --ignore-scripts
npm run gates
REAL_PHUX="$(command -v phux)" npm test   # the same suite on the real phux, with a mail store of its own
```
