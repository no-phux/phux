# An agent's conversation

An agent's conversation is a tile of `pages`, in place of its terminal and with the same `PaneRef` (`Share.talk`). It is
there when the agent's session offers it: the server follows the agent through the agent's own API, and the client
opens the output `conversation` of that session (`client/state/agent_talks.blood`). What the person writes and Stop are
calls to the session (`agent_tells.blood`). Nothing is read from the terminal or pasted into it.

`client/paper/talk.blood` makes one document of what was said. Each entry, or row of tools, is a section of it. When
more comes, the document is cut at the first section that changed and goes on from there, and so do its rows
(`Paper.goes_on`). What stands above never moves, and a mark or the row in view is known by its section
(`Reader.goes_on`). So a table in it is as wide as it needs, and does not move the column as in other documents.

`talk/` has the question at the end and the prompts of before. `pages/foot.blood` has all that stands below the text,
with the height of each: the question, what is in the way, the line, and who answers with Stop. In a hand all of them
fit a finger.

A question is the one that the waiting list has, and `told.blood` draws its body in both. The body of a permission is a
command or a change: it stands in letters of one width, as in `changes/`, and no line of it is left out. More than twelve
rows are folded and scroll, and below them stands which of them are in view. The answers are there as long as that is, or
all of it. Where a part would be hidden without that, the question has the way to its card instead. What an answer does
beyond this once stands above the answers, and who may use their own words finds `Something else…` after them.

On a phone, a question that changes or moves without the person takes no tap for half a second, as a card of the waiting
list does (`waiting/shifts.blood`).

A notice of the system can't be scrolled. So it has all that is said with a question, or no answer but the no
(`waiting/answer.blood`).
