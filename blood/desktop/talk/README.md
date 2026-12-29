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

A question is the one that the waiting list has. Its answers are shown only where all of it can be read, with what they
do beyond this once.
