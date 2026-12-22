**Phux app 0.1.103**: 14 changes since 0.1.102.

- Give up a session close the store keeps refusing
- Keep undo for panes of a session not read yet
- Keep a locked tab in its session
- Show the session a script kept, not its namesake
- Never open an existing session in a new window
- Open nothing between two sessions
- Give a new terminal in a session its own tab
- End a closed tab at once when undo is off
- End a session only when its every pane is closing
- Mark no tab active when the pane on screen is in none
- Note ids, a per-pane rate limit, and note history in resource show (#3834)
- Give a pane opened over an unread layout its own tab
- Act on whole tabs and never send an overtaken layout edit
- Keep a session listed until the server closes it
