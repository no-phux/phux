# Continuum

Continuum saves the workspace when a client detaches or a pane exits.
Restoring an archive recreates the layout. Running processes don't survive
an exit. When the last pane closes, the last archive with panes in it stays.

```text
client-detached ─┐
                 ├─ autosave → profile archive → phux archive import
pane-exit ───────┘
```

To save and restore manually, set `SOCKET` to the server socket and
`ARCHIVE` to the file path:

```sh
phux --socket "$SOCKET" archive export --output "$ARCHIVE"
phux --socket "$SOCKET" archive import "$ARCHIVE"
```

The profile defaults to `default`. Set `CONTINUUM_WORKSPACE_PROFILE` to
change it. Archives use [plugin state](../README.md#where-state-lives)
unless you set `CONTINUUM_DIR` or a specific `CONTINUUM_ARCHIVE`.

Moving an old checkout? [Preserve your archives](../README.md#moving-from-examplesplugins).
