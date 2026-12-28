---
group: build
order: 9
---

# A document that acts

For a [creator](./creators.md) whose tile is a text, such as a list, a report or
a board. An output with the format `text/markdown` is set as a document in the
desktop app, in the terminal client and on the phone, so send GitHub's Markdown:
headings, lists, tasks, tables, quotes and code. In the desktop app and in the
terminal client a heading of the sixth level (`######`) is quieter than the text,
with a line beside it, for the date over the messages of a day. A picture is a
link, or on the phone its words, and HTML is shown as it is written. Where the
phone has no room for the columns of a table, each row is an item: the first
column with words is its title, the others a line below it, then its buttons.

Four kinds of links do more, if the creator says that the words are all its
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
| `[Pat Hall](phux:who/owner)` | A person: "you" for the one who reads it, the name for all others. A paired device is `phux:who/credential/ID`, percent-encoded, with the `ID` that a [call](./creators.md) of theirs names in `by.party.principal` |

Only a link that is written out like these, in a paragraph, a heading, a list or
a table and outside every quote, does so. A reference (`[Take][1]`), an address
in `< >` and a picture never do, and in this format a reference is no link at all.

A button calls that [method](./creators.md) of your own block, and of no other,
as whoever pressed it. The arguments come as JSON, `{"task":"3"}`: every value
is a text, percent-encoded in the link. A refusal is said to the person in your
words. Nobody is asked first, so ask yourself before something is lost.

People press buttons with the pointer, or go through the links with Tab and
follow one with Enter.

What a person chose or pressed is known by what it calls. When your next output
has that button elsewhere, it is still that one; when it is gone, nothing is
called.

## What others wrote

Titles, names and messages that somebody else chose are not your own words, in a
quote (`>`) neither. In Rust, put each through `phux_resource::creator::words`.
Elsewhere do the same: make every line end and every other blank or control
character a space, take out the characters that turn text around or can't be seen,
and put a backslash before each of
``\ ` * _ { } [ ] < > ( ) # | ~ ! & = $ ^ + - . : @ /``. Otherwise the title of a
task could be a button.

[board.sh](../blood/desktop/scripts/board.sh) is a whole creator that does this.
