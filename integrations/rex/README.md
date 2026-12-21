# phux chat from Rex

The Rex action opens a named phux chat in a new terminal window. It runs
`phux chat run` on the Rex session's host so the receiving agent gets the
conversation record. Install phux and the agent's phux integration on that
host, and join or invite the chat there first.

From a Rex session, run the action directly from a phux checkout:

```sh
rex do integrations/rex/phux_chat.lua --action phux_chat chat=buddy
rex do integrations/rex/phux_chat.lua --action phux_chat chat=buddy agent=pi
```

The default agent is [Codex](../codex/README.md). To install the action,
copy `phux_chat.lua` beside Rex's `init.lua` and add
`require("phux_chat")` to `init.lua`. Run `rex config check`, then
`rex config reload` to make `rex do phux_chat chat=buddy` available.
You can bind it with arguments in `init.lua`:

```lua
rex.bind("shift+cmd+m", "phux_chat", { chat = "buddy" })
```

Validate the standalone action from the phux checkout:

```sh
rex config check integrations/rex/phux_chat.lua
luajit integrations/rex/test/action.lua
```
