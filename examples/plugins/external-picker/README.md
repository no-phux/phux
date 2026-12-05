# External picker (experimental)

This standalone Python 3 package demonstrates the shared `stdio-v1` wire types.
It asks for captured session pane facts, offers a client-owned picker, and pastes
one shell-quoted selection to the original captured execution. It never connects
to a server. File and project choices are a shallow scan of at most 1024 entries
in the captured pane's absolute cwd, on the **invoking machine**; a cwd on a
remote host is not a remote filesystem listing and may refer to an unrelated
local directory. Link choices are HTTP(S) URLs found in captured pane titles,
not terminal scrollback. No item is executed, and the paste has no newline.

This is a protocol example, not proof that the installed CLI, TUI, or Rune
support these effects. The client must implement and admit each effect; missing
capabilities, cancellation, refusals, stale targets and unknown delivery stop
the action without retry. A successful paste means the host acknowledged it,
not that a shell executed it. Plugins run as the user, not in a sandbox.

Run the protocol-level tests without a phux server:

```sh
python3 -m unittest discover -s examples/plugins/external-picker -p 'test_*.py' -v
```

Those tests copy the package elsewhere and simulate host replies. They do not
qualify installation, actual clients, target fencing, or the package lifecycle.
