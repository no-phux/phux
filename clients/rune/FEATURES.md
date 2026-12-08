# Features and the shell

Rune is a shell plus features. A feature lives under `src/features/<name>/`,
owns its state, presentation and views, and reaches the window only through
the registry in `src/features.rs`. The shell never names a feature at a seam:
it asks `features::ALL`, and the first feature that answers wins.

## The seams

`Feature` is one trait. Each method defaults to the window as it is without
the feature, so a feature implements only the seams it uses.

| Seam | Methods | Asked from |
| --- | --- | --- |
| Lifecycle | `launch`, `listen`, `before_poll`, `poll` | `run_desktop` before the loop, `Desk::listen`, `Desk::poll` (before/after requiring a client) |
| Resources it draws | `lists`, `draws` | `addressable`, `Desk::is_document` |
| Pane view | `pane` | `ui::panes::pane`, before documents and terminals |
| Overlays | `overlays` | the desktop root, above the window |
| Keyboard field | `owns_keys`, `key` | `Modal::FeatureField` |
| Sheet | `sheet_open`, `sheet`, `sheet_key`, `sheet_command` | `Surface::FeatureSheet`, `Modal::FeatureSheet` |
| Sidebar band | `sidebar` | the sidebar, between the list and the footer |
| Title bar | `titlebar` | the title bar's trailing group |
| Palette | `palette`, `palette_run` | the palette's full list; a `Target::Feature` row's pick |

Today `opencode` uses lifecycle, resources, pane, overlays and the keyboard
field; `changes` the sheet; `plugins` the sidebar, title bar, native extension
picker/input and diagnostics sheet, and manifest pane/profile palette discovery
([portable extensions](./EXTENSIONS.md));
`plugins::ui`, the in-app plugin UI ([PLUGIN_UI.md](PLUGIN_UI.md)),
lifecycle, the sheet, the sidebar, the title bar and the palette; and
`opened` lifecycle, for what macOS hands the app (folders, services,
AppleScript, Shortcuts, the Dock menu); and `status_item` lifecycle, for the menu bar
icon and its menu.

## Left direct

- State. `Desk::features` holds window-scoped feature state. `Desk::plugins`
  and `Connection::changes` predate it; the field ratchets hold them.
- `Desk` adapters (`desk/changes.rs`, `desk/plugin_actions.rs`) run window
  effects for one feature each.
- Shortcuts and palette items. `Shortcut::Changes` and the plugin actions
  are commands with their own dispatch, not seams.
- The plugin pump. It runs before `Desk::poll` checks for a client, so
  plugins keep running while disconnected; `Feature::poll` runs only with a
  client, after the shown resource is settled. `Feature::before_poll` also runs
  disconnected, so confined presentation admission can retire old VMs and
  reconcile catalog removal without borrowing a successor client.

## A new feature

1. Add `src/features/<name>/` with its state, presentation and view.
2. Add `pub(crate) mod <name>;` and, for window state, a field of
   `Features` in `src/features.rs`.
3. Implement `Feature` on a unit struct for the seams it needs, and list it
   in `ALL`.
4. Keep `cfg` gates (a cargo feature, desktop-only code) inside the feature:
   gate its modules and answer as absent where they are off.

A seam no feature has yet is added to the trait, with a default, and asked
once from the shell. `tests/policy/shape.rs` counts the shell's references
to feature modules, and the count only goes down.
