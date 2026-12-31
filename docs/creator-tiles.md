---
group: build
order: 8
---

# A tile that takes keys

For a [creator](./creators.md) whose flavor shows pictures and is used by hand,
such as a page, a game or a film.

## Keys and the pointer

A flavor with `"input": ["terminal.event/1"]` and `"size": "pixels"` gets what a
person does in its tile as `block_input`. Its body, base64 like all others, is
one event. Numbers are big endian:

| Bytes | Key | Pointer |
| --- | --- | --- |
| 1 | `0` | `1` |
| 4 | 0 released, 1 pressed, 2 held down | 0 pressed, 1 released, 2 moved |
| 4 | [Which key](../crates/phux-protocol/src/input/key.rs), wherever it prints what it does | 0 none, 1 left, 2 right, 3 middle, 4 to 7 one notch of the wheel up, down, left, right |
| 2 | Shift 1, Ctrl 2, Alt 4, Super 8, added up | The same |
| | 2 bytes: which of these its text used up. 1: whether it is part of a character that is not complete. Then its text, if any: `1`, 4 bytes for the length, UTF-8; or `0` | x and y in pixels of the size you were given, 8 bytes each (a double) |

First bytes that you don't know are other events, such as a paste. Let them go.
`input_need` says which right typing asks for, if `input` alone is too much or
too little.

## Its size

`block_resize` says how large a person sees it, in pixels, and `scale` how many
hundredths of a pixel one point has: 200 on a dense display, and 100 when it is
missing. [Film](../examples/film/README.md) is a whole program that does all of
this.

## Web pages

Web pages come from such a program too, of the plugin
[`browser`](../plugins/browser/README.md), which ships with phux and is on. It
opens `http` and `https` addresses and HTML, and any plugin
[can take its place](./plugin-creators.md#two-that-open-the-same). You don't start it: the server does when somebody opens a page there or runs one again, from
whichever computer. It ends by itself a minute
after its last page was closed, and the browser of a page ends with that page. A
browser that stops answering is ended after half a minute. Pages end with the
server, are opened again by the next one as shells are, and go on through `phux upgrade`.
With the plugin off they are away, and once it is on again they are opened again.

Which browser it is, and with which arguments, only the settings on the
computer of the pages say. Without them it is the Chrome or Chromium that is
found there:

```toml
[plugin-settings."com.phux.browser"]
command = ["chromium"]
```

`browser` under `[defaults]`, where this was before, counts while that is missing.

A page goes to `http` and `https` addresses, or is empty. Local files, `data:`
and the browser's own pages are refused, also when a page or a redirect asks for
them. A file is [shown](./resource-kinds.md#show-a-file-or-a-page) by its
content instead. Everyone in the session reads the address of a page without its
user, query and fragment: `…` stands for them. A secret in the path itself stays
visible. What it can reach on the network is what that computer can: see [who may
type in one](./authority.md#a-page-reaches-the-network).
