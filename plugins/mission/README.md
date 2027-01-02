# Missions

Who does what for one goal, and what is done. A mission is a session with a goal
and a list of tasks. What each agent does is read from its pane at that moment,
so nobody keeps it up to date.

It comes with phux and is off. To turn it on:

```sh
phux plugin enable mission
phux mission new "Ship the login page"
phux mission add "fix the redirect" -m "It loses the query."
phux mission start 1 claude-code
phux mission
phux mission board
```

The board is a tile with a button for what each task needs next. It shows the
mission of the session that it is in. `phux mission help` says the rest.

The goal and the tasks are values of the session, `mission` and `mission/1`. They
stay when the plugin is turned off and go with the session, and `phux kill` names
the open tasks first.

The program is in `blood/mission`. It uses only what any plugin can: this
manifest, the commands of phux, and for its board what any tile of a creator has.
