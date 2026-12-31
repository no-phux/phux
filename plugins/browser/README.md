# browser

Shows web pages, HTML and SVG as tiles. Every page has a Chrome or Chromium of
its own on the computer that the server runs on, and clients get its picture.

```sh
phux show localhost:3000
phux show report.html
```

What a page may do, and how long it lives, is in
[Web pages](../../docs/creator-tiles.md#web-pages).

## Turning it off

It ships with phux and is on. To do without it:

```sh
phux plugin disable browser
```

Texts and other pictures are still shown. Of an address `phux show` then says
that nothing here opens it. Pages that were open stay in their places, and are
opened again once the plugin is on.

## Settings

Without any it takes the Chrome or Chromium that it finds.

```toml
[plugin-settings."com.phux.browser"]
command = ["chromium", "--force-dark-mode"]
```

`command` is `chrome`, `chromium` or a path, and arguments for it. It is read
when a page starts. `browser` under `[defaults]` is the older place for the same
and counts while `command` is missing.

## Another browser

A plugin of yours that [opens the same addresses](../../docs/plugin-creators.md#two-that-open-the-same)
is asked instead of this one.
