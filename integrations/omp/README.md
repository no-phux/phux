# @phux/omp

Native Oh My Pi extension for CLI-backed phux terminal and agent tools.

```sh
omp plugin install @phux/omp
omp plugin upgrade @phux/omp   # move to the newest release
```

Put `phux` on `PATH` and start a local server. Use `/phux-status` to check
the connection and `/phux-attach` to get the attach command.
If a terminal tool returns `wrong_resource_kind`, use the document tool
named in the error.

It reports OMP's lifecycle to phux as an agent session stream, puts mail sent to
its pane into the conversation as a `phux.mail` follow-up through
`phux mail wait --lease`, and refuses input or destructive actions against its
own pane. See [coding agents](https://github.com/no-phux/phux/blob/main/docs/agents.md).

Tool and argument names match the phux MCP server's (`phux_ls`,
`phux_agent_list`, `phux_new`, `timeout_secs`, `retain_secs`). Earlier names
`phux_list`, `phux_panes`, `phux_create`, `timeout_seconds`, and `retain_seconds`
still work, marked deprecated. With this integration installed,
`phux chat run NAME -- omp` also receives mail outside a pane: the CLI validates
`PHUX_CHAT_RECORD` and selects its inbox without changing the generic address
or claim holder.
