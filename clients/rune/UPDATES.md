# Updates and release channels

Open **Settings** with the sliders button at the right of the desktop title
bar, even with the sidebar folded. The shortcut is ⌘, on macOS or
Ctrl-Shift-, on Linux; **Settings** in the palette works too. Choose **About &
updates**, or search Settings for **channel**.

**Phux** is the desktop app. **phux** is the local CLI and server. Their
version numbers are independent. A `+next.` suffix identifies a CLI build by
its commit, not a different desktop app. On iPhone the distributed app has its
own version and embeds this one; update it through TestFlight.

## The local phux installation

**Update phux with the app** uses the local CLI shown in Settings: the one the
app found at launch, not a second private installation. **Update server** runs
that CLI's updater and hands the live local server off without closing
sessions. A refused handoff offers **Retry server handoff** without installing
again. Even when the window shows a remote machine, this updates this
computer's phux, not the remote server.

When a package manager owns the CLI (an apt or dnf install), the switch is
gone: Settings names the command that updates it, such as `sudo dnf upgrade
phux`, and says its channel is managed outside the app.

An action the connected server is too old for (tab locks, changes, path search
or What works here) sends nothing. The palette marks it "server too old for
…", and choosing it says so. On this computer the notice offers **Upgrade
server**: it installs a due phux release, or else hot-swaps the server to the
phux already installed (`phux upgrade`). Panes survive and the window
reconnects on its own. A remote machine's server updates there with `phux
update`.

**phux release channel** offers:

- **Follow installed** (the default): keep the CLI's existing channel choice.
- **Stable**: numbered releases.
- **Next**: the latest green main build, ahead of numbered releases.

Selecting a channel remembers it and checks for updates; nothing installs
until you click the update action. Checking and installing use the same
channel. The CLI records its channel when an update installs, so later `phux
update` calls follow it too. **Follow installed** removes the app's override;
it does not reset the CLI to Stable. Package-managed installs show their own
update command and keep their own channel policy; the app never replaces them
through its own installer. Finish a check, staged app update or pending server
handoff before changing management or channels.

Development builds, and windows started with `--socket`, `--phux`,
`PHUX_SOCKET`, `PHUX_BIN` or `PHUX_PROFILE`, never modify phux. If the CLI is
missing, follow the [installation instructions](./README.md#install); the app
does not silently bootstrap another copy.

## The app

The app has one independent feed, not Stable/Next app channels. **Check
automatically** checks at launch and every six hours. A card in the window's
notification stack (in the selected corner, bottom right by default) offers
the update and never takes the keyboard.

**Download update** (**Download app update** when phux is also due) fetches
the archive and refuses it unless a release key signed its checksum and the
new build can draw a frame on this computer. The app then installs when you
quit, or now with **Restart now**, which reopens your session. Updates need a
copy in a writable place such as Applications.

On Linux the files are replaced as soon as the download is verified, so the
next launch is the new version however you quit, even if a server update is
still due. On macOS, while a server update is due, quitting leaves the app as
it was and drops the download; **Restart & update server** moves both.

The startup check draws off-screen: a build that fails only when opening a
real window can still install. Update outcomes go to `rune-update.log`; see
[Diagnostics](./GUIDE.md#what-it-does) for log locations and **Copy
diagnostics**.

## The former name

Before the rename (0.1.99 and older) the Mac app was **Phux Rune.app**. It is
**Phux.app** now; nothing else moved: the same bundle identifier
(`sh.phux.rune`), so the same privacy grants, login item, settings and logs,
and the same release assets and feed.

An older install updates itself the usual way. Its updater unpacks a directory
named `Phux Rune.app` and installs over its own path, so:

- The macOS release zip
  (`phux-rune-VERSION-macos-arm64.zip`) still holds the app as `Phux Rune.app`.
  That name is part of what installed apps fetch, like the asset's own name,
  and stays until those releases can no longer update; `cargo xtask qualify`
  refuses a zip without it. A release signs the app in a directory of that
  name (`cargo xtask package` leaves it so in `APP_DIR`), and the signing
  script names the zip's member after that directory. The DMG holds
  `Phux.app`: the script names it by the bundle's `CFBundleName`. The install
  script accepts the zip under either name and installs a bundle named Phux as
  `Phux.app`, removing an earlier `Phux Rune.app` beside it; a bundle from
  before the rename keeps its directory name.
- After that first update the Mac still shows one app, in the same place,
  named Phux Rune in Finder and the Dock and Phux in the menu bar.
- The next update the app installs lands as `Phux.app` in the same folder and
  removes the copy under the former name, so there is one app throughout. A
  restart from the update card reopens the renamed app.
- If a `Phux.app` is already in that folder, it is left alone and the copy
  you run keeps updating in place under its former name. Delete whichever you
  don't want.

A Dock icon kept for the former name may show a question mark after the
rename: drag Phux into the Dock again. Scripts say `tell application "Phux"`
and `open -a Phux`.
