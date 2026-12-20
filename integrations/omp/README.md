# @phux/omp

Native Oh My Pi extension for CLI-backed phux terminal and agent tools.

```sh
omp plugin install @phux/omp
omp plugin upgrade @phux/omp   # move to the newest release
```

Requires `phux` on `PATH` and a running local phux server. It registers the
shared phux tool set (list every resource kind, spawn, snapshot, send keys,
paste, run, wait, agent prompt and wait, resource wait, status, runtime info,
and the document reads `phux_documents`, `phux_tree_snapshot`,
`phux_tree_wait`, and `phux_surface_snapshot`, whose frame arrives as an
image; snapshot, wait, send keys and paste act on a terminal only and refuse
any other kind with `wrong_resource_kind`, naming the tool that reads it) plus
`/phux-status` and `/phux-attach`, reports OMP's lifecycle to phux as an
agent session stream, puts mail sent to its pane into the conversation as a
`phux.mail` follow-up through `phux mail wait --lease`, and
refuses input or destructive actions against its own pane. See [coding agents](https://github.com/no-phux/phux/blob/main/docs/agents.md).

Tool and argument names match the phux MCP server's (`phux_ls`,
`phux_agent_list`, `phux_new`, `timeout_secs`, `retain_secs`). The earlier
names `phux_list`, `phux_panes`, `phux_create`, `timeout_seconds` and
`retain_seconds` still work, marked deprecated, and are removed in 0.10.0.

With this integration installed, `phux chat run NAME -- omp` also receives
mail outside a pane. The CLI validates `PHUX_CHAT_RECORD` and selects its
inbox without changing the generic address or claim holder.
