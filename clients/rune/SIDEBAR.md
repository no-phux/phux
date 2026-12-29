# Sidebar navigation

The sidebar shows the work on every host: sessions and their screen-addressable
resources (terminals, accessibility trees, pixel surfaces and supported
documents). See [What the phux app does](./GUIDE.md#what-it-does) for the rest
of the app.

## Views

How the list is organized is a view, and a view is configuration
([Sidebar views](../../docs/config.md#sidebar-views)). A view says what the
list nests by (host, project, session, state, kind), which hosts and rows it
shows, their order, what starts folded and how dense it draws. The shared
outline engine (`phux_client_runtime::outline`) turns the window's facts into
that tree; `src/ui/sidebar/outline.rs` draws it.

Built in: **Sessions** (host, session; other hosts folded), **Projects**,
**Hosts**, **Needs attention** (by state, loudest first) and **Flat**. Click
the view name above the creation buttons to choose one or search your
configured `[sidebar.views]`. **Switch** beside it opens recent sessions and
searches conversations. You can also type “Sidebar view” in the command
palette. The pick and fold choices are remembered. `config.toml` is read
again when it changes, so an edited view redraws without a restart.

## Hosts

Every host is one kind of group: this host, a hub's satellites (live over
this window's connection), and every registered host (listed when its group
is open, or always in a view that does not nest by host) feed the same
outline. This host's name heads the sidebar in its picker, so its group draws
no second heading. Pressing another host's session moves the window there,
unless its only route is SSH. The host picker, search and Inbox share the
header row below the native window controls.

## Folding

Click a session’s arrow to collapse or expand its panes without switching
sessions. Click the name to open the session. With the name focused, press
Left to collapse or Right to expand. For a host, project, state or kind,
click anywhere on its heading. A collapsed group keeps its counts. The current host and
the group containing the selected pane start open. The app remembers which
groups you fold or open in each view.

## States and attention

Each pane shows what it is doing: a declared agent's name and state (working,
blocked or asking needs you; done waits until you look), a running command, a
long command that finished or failed while you were elsewhere, and a bell.

Declared program/config glyphs take precedence over bundled Claude, Codex and
OpenCode marks. Other tools and resource kinds have neutral glyphs, never a
guessed provider or live URL. State keeps its shape, colour and spoken word.
Machine and project headings keep the count of what needs you under them,
folded or not. ⌘J jumps to what needs you; ⌘B folds the sidebar.

## Sessions and moving work

On desktop, right-click a session and choose **Pin Session** to keep a
shortcut above the list; right-click the shortcut to unpin it, or search for
**Pin session** / **Unpin session** in the palette to act on the current
session. Pins are saved on this device for the connected server and follow
session renames; they leave the shared order alone. Collapse **Pinned** to
save space. Pinning needs a live connection with stable session identities.

Session names line up with the titles beneath them. The count is panes, not
tabs. **+** adds a pane to that session; **+ Session** in the footer creates a
separate session. On desktop, hover a session to reveal **+** and **×**;
**Always show session actions** in Appearance keeps them visible.

A row is one line: an app tile in the program's colour (a shell's terminal, an
agent's brand, another tool's initial), its name, and where it is in dim ink,
which gives way first. State rides on the tile's badge, and what needs you
also takes the detail's place in its tone. A view that nests by project
(**Projects**, or your own) draws a project heading, led by a folder, above
its sessions. What you are looking at has the one filled row; when its
session is folded, the session label takes the fill instead. An open session's
rows show their own state, so only a folded session keeps a dot for what
waits inside. `merge-single = true` draws a one-row session as that row, its
name beside it; the name is still its select, rename and reorder handle.

Every local session has a **×** close action; closing asks before ending the
named session and its running work. Click a header to open it, double-click
its name to rename it, or drag it to reorder. Right-click a local session for
its menu, as the phone's held menu offers: **New Tab in Session**, **Pin
Session**, **Rename Session…**, **Move Up**, **Move Down** (the same order a
drag writes) and **Close Session**. It acts on that session without selecting
it.

Right-click a row for that row alone. A tab of the session on screen has
[the tab menu](./KEYBOARD.md); a row of another session offers **New Tab in
Session**, **Rename Session…** and **Close Tab** (**Close Pane** for a pane no
tab holds), which leaves the rest of its session open.

When a terminal has one paired OpenCode conversation, the terminal keeps its
name. Click the conversation title beside it to open OpenCode, or the
terminal name to go back; discovering a conversation does not open it.

Drag a tab row onto a sibling tab to reorder it inside the session. Drag a
split by its title to move the whole tab; click the individual pane names to
focus them. These gestures work with the top tab strip hidden.

Drag a terminal or document row onto another session's header or rows to
move it there; an empty session accepts drops too. Dragging a tab onto a
session moves its members together. Moves stay on the same host and take
effect after the server accepts them; dropping outside the session list or
cancelling leaves them alone.

A folder dragged from Finder onto the session list opens a new session at
it. Drag the sidebar's trailing edge to resize it: the width is remembered,
the arrows step it once the edge has focus, and a double-click hands the
width back to the window (or `[rune] sidebar-width`, which wins at launch).

Only a split tab (more than one pane) shows an inline member list. Its main
press shows the pane its tab last had the keyboard in, or its lead pane.
Click a member directly, or use Left/Right on the focused row to move between
members.
