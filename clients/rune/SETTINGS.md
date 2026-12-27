# Settings

Settings on the phone has grouped **Appearance**, **Terminal**,
**Notifications**, **Remote hosts**, **Developer**, **Labs** and **About**
pages. Search matches names, descriptions, categories and current values
across all of them, including aliases such as **font**, **zoom** and
**colours**.

- **Theme** opens the live-preview palette; picking one keeps it and Cancel
  restores the old theme, both returning to Settings.
- **Style** (Appearance) keeps the same colours while switching between
  Classic (raised controls) and Angular (flat, square controls). Classic
  remembers its own **Square corners** switch. Changing the theme leaves the
  style in place.
- **Colour scheme** (Appearance) is Auto, Light or Dark: Light and Dark pick a
  theme in that scheme, Auto follows the system.
- Settings with more than two values open the app's own menu at the row.
- **Font** offers the system monospace, bundled JetBrains Mono and two
  platform fonts. `font_family` prefs or `[rune] font-family` can name any installed
  family, which the menu then lists too; one not installed shows the
  system's.
- Escape on a hardware keyboard clears the search, then goes back a level.

Settings changes are saved immediately. A `[rune]` table in `config.toml`
overrides any saved setting (its row says **Set in config.toml**;
[config](../../docs/config.md#rune)).

A program's own OSC colours beat the theme.
