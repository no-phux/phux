---
group: customize
order: 0.65
nav: Coming from the old desktop app
---

# Coming from the old desktop app

Start the new desktop app and work on. It finds what you had, and changes
none of the old files. The old app itself does not work with phux 2.0 and is
[put aside](./install-options.md#desktop-app).

The first start says how much came along. **Settings › General › From the old app**
lists each thing, and what did not come along.

## Found where it was

Both apps read these, so a change shows in both:

- your computers (`phux host ls`), sessions and panes
- plugins (`phux plugin list`), and your Lua in `init.lua`
- themes from `phux theme install`, and `[theme]` in `config.toml`
- fonts, text size, cursor, copy on select, Option as Alt and notifications
  from `[rune]` in `config.toml`

The new app asks once for each plugin what it may do, even if you trusted it
before.

## Copied once

These go to `desktop.toml`, beside `config.toml`. After that the two apps no
longer change each other.

- what you chose in the old app's own settings: theme, font, text size,
  cursor, copy on select, Option as Alt, notifications, contrast, line height,
  secure keyboard entry and the menu bar icon
- shortcuts from `[rune.keys]`, with sequences such as `ctrl+b>v`, keys for
  plugins and keys you switched off
- `notify = false` for both `done` and `failed` in `[rune.activity]`

A choice you already made in the new app stays. To copy again, remove the
`[old-app]` table from `desktop.toml` and restart the app.

## Not copied

The new app doesn't have these yet:

- **Look:** glass, background pictures, density, motion, interface size, the
  system's accent colour, font features and weight, cell width, cursor
  thickness and glide, padding colour, Display P3
- **Around the panes:** tab bar, title bar, sidebar views and width, quick terminal,
  tab previews, corner of the messages
- **Behaviour:** smooth scrolling, trackpad gestures, asking before closing,
  alerts for the pane in front, the time to undo a close, reading output aloud
- **Keys:** key modes, `key-defaults = false`, F13 and above, and shortcuts for
  commands that aren't there, such as `popup`
- **Themes:** a theme from a file, until you run `phux theme install` on it,
  and following Ghostty or Omarchy
- **Activity:** colours and sounds of a state, except the sound of the bell
