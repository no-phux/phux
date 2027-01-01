---
group: more
order: 1
nav: Install options
---

# Install options

Look up another way to install phux, change channel, or take it off again.

For a normal install, [one command is enough](./install.md).

## Requirements

| OS | Architecture | Notes |
| --- | --- | --- |
| macOS 14.4+ | Apple silicon | no Intel build; phux 1.x, which **stable** still is, runs on macOS 11+ |
| Linux | x86_64, arm64 | glibc 2.35+ (Debian 12, Ubuntu 22.04); no musl |
| Windows | x64, arm64 | the Linux build in [WSL 2](#windows-wsl) |

The install script needs `curl` or `wget`, `tar`, and `sha256sum` or
`shasum`.

## Install script

```sh
curl -fsSL https://phux.sh/install | sh -s -- --help
```

Use `--dry-run` to see the source and destination.

- **Linux packages:** on Debian, Ubuntu, Fedora and RHEL, an unpinned stable
  install tries the [signed package repository](#linux-package-repositories)
  as root or with sudo, and falls back to the archive if unavailable.
  `--no-repo` or a version pin selects the archive.
- **Program:** `phux` goes in `~/.local/bin` by default, with `phux-mcp`, an
  older name of `phux mcp`. The installer adds that directory to `PATH` unless you pass
  `--no-modify-path`. It checks the archive's SHA-256 and, if `minisign` is
  on `PATH`, the checksum's signature. `PHUX_REQUIRE_SIGNATURE=1` requires
  that signature for archive installs.
- **Linux service:** it offers `phux service install --adopt` (a systemd user
  unit plus linger) to run after logout and start again at boot.
  `--no-service` skips the offer. A reboot ends live processes; check
  [recovery](./recovery.md#before-a-reboot) first.
- **macOS:** every installer channel (`stable`, `lts`, `next`) includes
  [phux Server](#macos-permissions).

## Linux package repositories

To install stable manually, choose your distribution.

**Debian or Ubuntu**

```sh
R=https://github.com/no-phux/phux/releases/download
sudo install -d -m 755 /etc/apt/keyrings
sudo curl -fsSLo /etc/apt/keyrings/phux.asc $R/repodata/phux.asc
echo "deb [signed-by=/etc/apt/keyrings/phux.asc] $R repodata/" | sudo tee /etc/apt/sources.list.d/phux.list
sudo apt update && sudo apt install phux
```

**Fedora or RHEL**

```sh
sudo curl -fsSLo /etc/yum.repos.d/phux.repo https://github.com/no-phux/phux/releases/download/repodata/phux.repo
sudo dnf install phux
```

The signing key is
[`packaging/phux.asc`](https://github.com/no-phux/phux/blob/main/packaging/phux.asc),
fingerprint `0F3D4046E72D0CB23784A58B043A18DFD4D1A4D5`. Each release also
carries `.deb` and `.rpm` files.

## Homebrew

```sh
brew install no-phux/tap/phux
```

On a Mac, `brew install --cask no-phux/tap/phux` brings the [desktop app](#desktop-app)
and `phux` with it. `brew upgrade` brings the newest of both.

## Nix

The flake builds `phux`. To use prebuilt binaries,
trust the `phux.cachix.org` cache first:

```sh
cachix use phux    # or add the substituter and key from flake.nix's nixConfig
nix run github:no-phux/phux -- --version
nix profile install github:no-phux/phux
```

In a flake, use `inputs.phux.packages.${system}.default`. Nix builds
uncached revisions locally. On a Mac with Apple's chip it takes the published `phux`
of the release that the flake names, and builds nothing. Update with `nix profile upgrade phux`.
There is none for an Intel Mac: 2.2.2 is the last that Nix builds for one,
`github:no-phux/phux/v2.2.2`.

## macOS permissions

Full Disk Access, Screen Recording and Accessibility are optional. Each
grant applies to **every program in every pane** on that server. Check
which app macOS lists before granting access:

```sh
phux server permissions                          # what the server holds, and which app it is charged to
phux server permissions --open full-disk-access  # open that Settings pane and print what to add
```

The install script and `phux update` keep the signed, notarized **phux Server**
app under `~/Library/Application Support/sh.phux/Server/Versions/Current`.
Grants survive updates and switches between `stable`, `lts` and `next`.
Homebrew, Nix and source builds omit the bundle.

When the CLI, the desktop app or `phux service install` starts the bundled
server, grant access to **phux Server**. If you run `phux server` in the
foreground, macOS attributes access to your terminal instead.

In the desktop app, **Manage Permissions** in the command palette does the same.

Screen Recording and Accessibility apply at once to programs that you start after
you allowed them. For Full Disk Access, `phux doctor` reports a pending grant, and
`phux upgrade` keeps the old permission. **Save your work first:** `phux server restart` applies the
grant and [ends running jobs](./concepts.md#what-survives-what). Run it
from outside phux.

## Windows (WSL)

The server, panes, config, and agents live inside a WSL 2 distribution
(Ubuntu 22.04 or newer), and you attach with the TUI in Windows Terminal.
There is no native Windows desktop app
([decision](./decisions.md#not-doing)). In an administrator PowerShell, if
you have no WSL yet:

```powershell
wsl --install -d Ubuntu
```

Then, in Ubuntu:

```sh
sudo apt-get install -y curl ca-certificates
```

As the default non-root user, choose one:

- Ubuntu only: run `curl -fsSL https://phux.sh/install | sh` in Ubuntu.
- Ubuntu and PowerShell: run this in PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/no-phux/phux/main/scripts/install-windows.ps1 -OutFile install-windows.ps1
.\install-windows.ps1 -Distribution Ubuntu   # a name from wsl --list --quiet
```

This installs both binaries in `~/.local/bin` in Ubuntu and adds the
launcher directory `%LOCALAPPDATA%\phux\bin` to your Windows `PATH`.
Use Linux paths (`/mnt/c/...`). For a Windows MCP client, call WSL directly:

```json
{
  "command": "wsl.exe",
  "args": ["--distribution", "Ubuntu", "--exec", "sh", "-c", "exec ~/.local/bin/phux-mcp"]
}
```

## Desktop app

The [desktop app](./blood-desktop.md), Phux, needs macOS 14.4 on Apple
silicon, or Linux with Vulkan and glibc 2.35. To type with an input method on
X11, also install `libxcb-imdkit` (`libxcb-imdkit1` on Debian and Ubuntu);
Wayland needs nothing more.

```sh
curl -fsSL https://phux.sh/install | sh -s -- --app
```

The installer brings the CLI of the same release. On macOS, the app goes in `/Applications` if writable,
otherwise `~/Applications`. On Linux it uses the data directory: an absolute
`$XDG_DATA_HOME` or `~/.local/share`. Override the app directory with
`--applications-dir` or `PHUX_DESKTOP_APPLICATIONS_DIR`.

`phux update` then
brings the newest of both, and `phux update --rollback` takes back what the
last version of phux came with, also with `--applications-dir`. An app that came
with another copy of phux, or that you moved, stays as it is, and `phux update`
names it. With `--version`, `phux update` changes the CLI alone.

On a Mac the app is `Phux.app`. Up to 2.1.0 it was `Phux Blood.app`, and `phux update`
or the installer renames it. Going back to such a version gives it that name again.

The desktop app before it was called Phux too, and does not work with phux 2.0. Its
`Phux.app` or `Phux Rune.app`, or its menu entry on Linux, is renamed to `.phux-older-app` where it
was, and `phux://` links open the new app. Delete it when you like. Any other app with
the name `Phux.app` stays, and ours then stays `Phux Blood.app`.

To remove the app
from a Mac, delete `Phux.app` and `.phux-blood-previous` beside it. On
Linux delete `phux-blood`, `.phux-blood-previous` and
`applications/sh.phux.blood.desktop` from the data directory. phux and its
sessions stay.

## Containers

[`examples/container/`](../examples/container/Dockerfile) has a Dockerfile
and a one-replica Kubernetes StatefulSet.

```sh
docker build -t phux examples/container
docker run -d --init --name phux -v phux-state:/home/phux/.local/state/phux \
  -v phux-config:/home/phux/.config/phux phux
docker exec -it phux phux
```

`--init` reaps pane processes. The volumes preserve sessions and config.
Restarting ends running jobs; [restore rules](./recovery.md#what-starts-again)
determine what relaunches.

## Which version do I need?

Install the part you want. **Version numbers do not need to match:** the
[protocol major](./compatibility.md) decides whether a client can connect,
and the server advertises the features it supports.

| What you use | What to check | How it updates |
| --- | --- | --- |
| CLI and server | `phux version` | Package manager or `phux update` for archives |
| Desktop | **Settings → General** | With the CLI, by `phux update` or in the app |
| iPhone | [TestFlight access](https://phux.sh/download/ios) | TestFlight |
| Android | Play Store | Play Store |
| Phone browser | [Web client](https://phux.sh/phone) | Reload the page. |

[Agent integrations](./agents.md) also have their own versions. A change on
`main` is not necessarily in any of these downloads.

## Update

Inspect without installing or starting a server:

```sh
phux version                     # CLI and live server, including protocol
phux channel                     # selected CLI channel, install source and available build
phux update --check --channel stable  # compare without changing channels
```

A label like `0.181.0+next.b7b446c` identifies a build of **Next**. That channel
was called **Blood** while phux 2.0 was made: `blood` still means `next`, and an
install that followed it goes on with Next by itself. Two
builds with the same package number can be different commits. Older servers
may report only the package number, so it cannot prove which build is running.

For a direct archive install:

```sh
phux update            # install from the saved channel and hand off the server
phux channel next      # the newest published green main build, with its desktop app
phux channel stable    # return to numbered releases
phux update --rollback # undo the last update: its binaries and channel
```

Coming from phux 1.x, what runs in your 1.x server goes on in it, and
[your sessions come along](./recovery.md#coming-from-phux-1x).
On a Mac phux needs macOS 14.4 or newer; on an older one, the installer and
`phux update` stop before they replace anything.

For Homebrew, apt, dnf or Nix, use that manager instead.
`phux update --check` reports who owns the install. `phux upgrade` hands a
running server to the binary already on disk; it downloads nothing. Use it
after a package manager update or if a handoff needs a retry. A remote server
is updated on its own machine.

## Downgrading

An older phux refuses a newer store with `org store schema version N is newer than this binary reads (M)`. Before installing an older release:

1. `phux archive export -o sessions.json`
2. `phux kill --server`
3. Back up `work/` in the [state directory](./reference/files.md#state) and `phux.two/` beside it.

Never move `phux.two/` or `work/` aside to start empty: the server loses track of every pane. `work/` migrates on first open, breaking older binaries.

## Version errors

**`this phux is older than the server`**, or `incompatible protocol: client
offered X, server requires Y` with a higher Y. The server was updated and this
program was not. Nothing is wrong with the server; leave it running.

1. Update phux here: `phux update`, or your package manager.
2. Start the program that complained again: it keeps the version it started with.

**`the server is older than this phux`.** Everything in it keeps running, and the
phux that started it can still open it. It changes version only when it
restarts, which ends what runs in it, so finish there first.

**`the running server is X; this binary is Y`.** Run `phux upgrade`; panes survive.

**Update fails with `new binary failed validation` and an `extends layer ... No such file or directory`.** Fix the missing `extends` path, run `phux config check`, and retry.

## Shell completion

The apt and dnf packages install bash, zsh and fish completions
system-wide. For archives, the script checks `$SHELL` and tries to install
completions for that shell only. If prompted, add the printed line to
`.zshrc`. The script may separately update `PATH` there.

Tab suggests registered hosts for `--remote` and theme names. For local
targets it waits up to 300 ms for a running server to list sessions and
panes. To install or refresh completions by hand:

```sh
phux completion zsh --install          # also bash, fish, elvish, nu, powershell
phux man | man -l -
```

## Build from source

Install the [platform packages](./development.md#platform-packages), then:

```sh
git clone https://github.com/no-phux/phux && cd phux
just install-dev
```

It fetches the pinned Blood compiler and installs `phux` into Cargo's bin
directory, usually `~/.cargo/bin`. The network code, which is Rust, is
compiled only when no finished one fits.

Such a build is a developer's: it uses the `dev`
[profile](./reference/files.md#profiles) wherever it is, with sessions of its
own, and never touches a released phux. Check the
active profile with `phux doctor`. See [Development](./development.md).

<a id="cargo-install"></a>
If you installed phux with `cargo install`, which builds no new one any more,
put the published phux in its place, and what runs goes on:

```sh
curl -fsSL https://phux.sh/install | sh -s -- --install-dir ~/.cargo/bin
```

From then on `phux update` updates it. Don't run `cargo uninstall phux`
afterwards: it would remove the new one.

## Uninstall

Save work in **every session** and run these steps from outside phux.
Undo `phux skill setup` with `phux skill remove`. Remove any agent shims
with `phux agent uninstall-shim` and any service with `phux service uninstall`.
If the server is still running, `phux kill --server` ends all sessions.

For an archive install, remove `phux` and `phux-mcp` from the install
directory (default `~/.local/bin`). Keep config and state for a reinstall.
Before deleting data, back up the [files](./reference/files.md) you need.
On macOS the server bundle lives in `~/Library/Application Support/sh.phux/Server`.
Use `brew uninstall phux`, `sudo apt remove phux`, or `sudo dnf remove phux`
for a package install. [Remove the desktop app](#desktop-app) too.
Of the app before it, on Linux, remove the `phux-rune` launcher from `~/.local/bin` or your
`--install-dir` and the `phux-rune` folder from the app directory. Remove
`applications/sh.phux.rune.desktop` from the Linux data directory even if
you chose a custom app directory. On Windows, delete `phux.ps1` and
`phux-mcp.ps1` from `%LOCALAPPDATA%\phux\bin` and take it off `PATH`.
[File locations](./reference/files.md) lists the rest.

## Install errors

- `no phux release for <os>/<arch>`: no build for your platform; see
  [Requirements](#requirements).
- `checksum mismatch for <file>`: nothing was installed; run the script
  again.
- `phux: command not found`: open a new shell, or add `~/.local/bin` to
  `PATH`.

Anything else: [Troubleshooting](./troubleshooting.md).
