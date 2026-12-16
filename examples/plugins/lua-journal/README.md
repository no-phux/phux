# Lua event script plugin

[phux-plugin.toml](./phux-plugin.toml) declares one `[[lua.scripts]]` entry,
[lua/journal.lua](./lua/journal.lua). It is a Rex event script: `rex.on`
handlers that the server keeps running as their own process. It prints one
line for each session that opens or closes and each bell.

From a phux checkout:

```sh
phux plugin validate examples/plugins/lua-journal
phux plugin link examples/plugins/lua-journal
phux config reload                    # the server starts the script
phux plugin inspect com.phux.example.lua-journal   # journal: running
phux plugin log --startup com.phux.example.lua-journal/journal
```

Look for `listening` in the log. Open a session and run the log command
again to see `#1 session created …`. The header gives the log file path.

When the script exits with an error, or its process dies, the server starts
it again after a delay that grows with each failure. A script that calls
`rex.stop(0)` stays stopped.
[Lua event scripts](../../../docs/lua.md#plugin-event-scripts) has the details.
