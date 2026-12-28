# An agent's conversation

An agent's conversation is a tile of `pages`, in place of its terminal and with the same `PaneRef` (`Share.talk`). It is
there for any program that writes `phux.transcript/v1` to a session of its pane. The client reads that and sends
(`client/state/agent_talks.blood`), `client/paper/talk.blood` makes one document of it, and `talk/` has the question
at its end and the prompts of before. Nothing is sent while the agent asks something: an Enter would answer it.
