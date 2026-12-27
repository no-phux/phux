---
group: build
order: 9
---

# A document that acts

For a [creator](./creators.md) whose tile is a text, such as a list, a report or
a board. An output with the format `text/markdown` is set as a document in the
desktop app and in the terminal client, so send GitHub's Markdown: headings,
lists, tasks, tables, quotes and code. A picture is a link, and HTML is shown
as it is written.

Three kinds of links do more, if the creator says that the words are all its
own: with the format `text/markdown;by=creator`. Declare both formats, this one
first, and name in each output the one that it is in. In plain `text/markdown`
they are only words. Send that when you show a file or anything else that a
guest or a program may have written. A client that doesn't know these links still
shows their words.

| Write | It is |
| --- | --- |
| `[@31](phux://pane/@31)` | A link that goes to that block, read from where your block is. `phux://pane/box/@31` is one on a linked computer, `phux://session/work` a session |
| `[failed](phux:as/bad)` | The word in the colour of its meaning: `good`, `warn`, `bad`, `busy` or `quiet` |
| `[Take](phux:do/take?task=3)` | A button |

A button calls that [method](./creators.md) of your own block, and of no other,
as whoever pressed it. The arguments come as JSON, `{"task":"3"}`: every value
is a text, percent-encoded in the link. A refusal is said to the person in your
words. Nobody is asked first, so ask yourself before something is lost.

People press buttons with the pointer, or go through the links with Tab and
follow one with Enter.

## What others wrote

Also in a document of your own, in a quote (`>`) no word is coloured, no button is made and no block is linked,
so put there what somebody else wrote, with `>` before each of its lines.
Anywhere else, put a backslash before `[ ] | * _ < > # ~`, backquotes and
backslashes, and take out line breaks. Otherwise the title of a task could be a
button.

[board.sh](../blood/desktop/scripts/board.sh) is a whole creator that does this.
