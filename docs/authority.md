---
group: internals
order: 3
title: Authority over pages
---

# Authority over pages

Some content reaches further than its tile. Whoever types in a web page chooses where the browser goes.

So a creator can name a class for what its blocks show and take: `page`,
`window` or `display`. A grant holds for content of a class only if it names
that class, or that very block. phux's own web pages are of the class `page`.

## Watching

| Caller | Sees pages |
| --- | --- |
| The owner, at this computer | All |
| `observe@page` | Those on this computer |
| `observe@page:HOST` | Those on `HOST` |
| `observe@resource:KEY` | That one block |
| Any other grant, also one on the session or on everything | None. It lists the block, and not what it shows |

`phux workload ungrant` takes one back, also from connections that are open.

## Control

`input@page`, `input@page:HOST` and `input@resource:KEY` do the same for typing,
clicking, pasting and copying, and `create@page` for opening one. `?input@page`
holds each of them for approval ([security](./security.md#held-actions)).

What another computer shows takes two grants: yours on this one, and that of
this computer on the other.

## Approval

`?` holds a verb on any kind of block: closing one, input sent
with `phux send-keys` or `phux paste`, answers, and every method of a creator
that takes them. What is about this moment, such as typing in an open view, is
refused.

- Only the owner decides, on the local socket or from a device paired with a
  whole grant. Holding the permission is not enough. Every program that runs as
  the owner has that socket, also one in a pane.
- The server in Blood is stricter on purpose: nobody decides what was asked from
  the block that they are in, and a program that left its block, or that phux
  can't place, decides nothing.
- The owner is shown what would happen and what was sent with it. If that has
  changed by the time of the yes, nothing is done.
- An upgrade of the server refuses all that waits. Ask again after it.

## One block

A grant on `resource:KEY` is for that block and says nothing of the rest. Who has
`input` by it alone types into the block and uses what it offers to who types.
They answer none of its questions: that takes `input` on its session, on this
computer or on everything. `phux pair --only` [gives such a
grant](./remote-reference.md#inviting-somebody-to-one-block).

## A page reaches the network

Whoever may type in a page, or open one, reaches from it what the computer that
runs it reaches: its own `localhost`, the router, and other devices of that
network. So no grant on a session, a computer or everything includes pages. They
are in a grant only when `page` is named in it, and `phux workload grant` says
what that gives.

## Handing off

A person can take over a page from an agent, say to finish a sign-in from their
phone. While someone holds the input of a block, what others put into it is
refused. It ends when the holder says so, when its time is up, or with the block.
A person can always take it, and an agent cannot take it from a person.
