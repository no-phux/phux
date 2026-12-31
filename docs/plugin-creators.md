---
publish: false
---

# A plugin that makes tiles

A [plugin](./plugins.md) can bring [creators](./creators.md). Each is started when
somebody opens something of it, or runs it again, and not before:

```toml
[[creators]]
name = "acme.web"
command = ["python3", "web.py"]
opens = [{ flavor = "site", schemes = ["https"], formats = ["text/html"] }]
```

- `name` is what the program registers as. Names that begin with `phux.` are taken.
- `command` runs in the plugin's folder. `phux` as its first word is the phux that
  the server is. It should end by itself when it has had no tile for a while.
- `opens`, if anything, says what `phux show` and `phux spawn --app chrome
  --browser` may give to a flavor. For an address of one of `schemes` it is
  opened with the options `{"url": "https://…"}`. For content in one of
  `formats`, with `{"name": "report"}`, and `"network": true` if it may use
  that. The content then comes with the method `write`, as `phux show` does it
  again whenever the content is new. `text/html;network=none` is HTML that must
  not use the network.

## Two that open the same

When two plugins open the same, the first one gets it: yours in the order of
`[[plugins]]`, then those that ship with phux. So a browser of your own takes
the place of the one that ships, for the schemes and formats that it names.

## Off and on again

Turn the plugin off, and its program is ended. Its tiles stay where they are,
and once it is on again they are run again. `min_phux_version` has to be a phux
that knows `[[creators]]`.

## Its settings

What a plugin wants to know from a person belongs into
`[plugin-settings."PLUGIN ID"]` in `config.toml`. phux passes over that table;
the program reads it itself.
