---
group: start
order: 1
slug: installation
nav: Install
---

# Install

On [supported systems](#requirements), choose **one** method. For
Homebrew, run `brew install no-phux/tap/phux`. For the installer, run:

```sh
curl -fsSL https://phux.sh/install | sh
```

Open a new terminal so it picks up any `PATH` changes. Run `phux --version`
to check which build your shell finds, then `phux doctor` to check the
setup. [Start your first session](./getting-started.md#in-a-terminal)
or [install the desktop app](#desktop-app).

## Requirements

| OS          | Architecture   | Notes                                          |
| ----------- | -------------- | ---------------------------------------------- |
| macOS 11+   | Apple silicon  | no Intel build                                 |
| Linux       | x86_64, arm64  | glibc 2.35+ (Debian 12, Ubuntu 22.04); no musl |
| Windows     | x64, arm64     | the Linux build in [WSL 2](#windows-wsl)       |

The install script needs `curl` or `wget`, `tar`, and `sha256sum` or
`shasum`.

## Install script

```sh
curl -fsSL https://phux.sh/install | sh -s -- --help
```

`--help` lists every option (channel, version pin, install directory,
`--rune`, `--dry-run`). The script checks the SHA-256 before unpacking, and
the release signature too when `minisign` is on `PATH`;
`PHUX_REQUIRE_SIGNATURE=1` refuses to install without it.

- Debian, Ubuntu, Fedora, RHEL: it adds the
  [apt or dnf repository](#linux-package-repositories) with sudo, so phux
  updates with the system. `--no-repo` installs the archive instead.
- Elsewhere: `phux` and `phux-mcp` go in `~/.local/bin`, added to your
  shell profile unless `--no-modify-path`.
- Linux: it offers `phux service install --adopt` (a systemd user unit plus
  linger) to run after logout and start again at boot. A reboot ends live
  processes; check [recovery](./concepts.md#before-a-reboot) first.
  `--no-service` skips the offer.
- macOS: a stable release also installs [phux Server](#macos-permissions).

## Linux package repositories

Signed apt and dnf repositories carry the stable channel. By hand:

```sh
R=https://github.com/no-phux/phux/releases/download
# Debian, Ubuntu
sudo curl -fsSLo /etc/apt/keyrings/phux.asc $R/repodata/phux.asc
echo "deb [signed-by=/etc/apt/keyrings/phux.asc] $R repodata/" | sudo tee /etc/apt/sources.list.d/phux.list
sudo apt update && sudo apt install phux
# Fedora, RHEL
sudo curl -fsSLo /etc/yum.repos.d/phux.repo $R/repodata/phux.repo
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

## Nix

The flake builds `phux` and `phux-mcp` from source. Apple silicon macOS and
x86_64 Linux are tested; arm64 Linux uses the same recipe, untested.

```sh
nix run github:no-phux/phux -- --version
nix profile install github:no-phux/phux
```

In a flake, use `inputs.phux.packages.${system}.default`. There is no
binary cache, so the first build compiles the terminal engine with Zig and
then phux, which takes several minutes. `phux update` leaves a Nix install
alone; update with `nix profile upgrade phux`.

## macOS permissions

macOS charges every program in a pane to the server, so the server holds
the Full Disk Access, Screen Recording, and Accessibility grants for
everything you run in phux. phux itself needs none of them, and every grant
is optional.

The install script and `phux update` keep a signed, notarized
**phux Server** app at
`~/Library/Application Support/sh.phux/Server/Versions/Current` on every
channel (`stable`, `lts`, `next`), so System Settings lists one row and a
grant survives updates and channel switches. Grant once. Homebrew, Nix, and
source builds install no bundle, so macOS treats each of their builds as a
new program.

```sh
phux server permissions                          # what the server holds, and which app it is charged to
phux server permissions --open full-disk-access  # open that Settings pane and print what to add
```

A server phux starts for you (the first `phux` or Rune, or
`phux service install`) is charged to **phux Server** itself, whichever
terminal or app asked for it. Only a server you run in the foreground with
`phux server` is charged to the terminal it runs in.

Run `phux server restart` after granting: it restarts the server (through
its service unit, when one is installed) and relaunches the programs in
panes. macOS gives the server, and everything in its panes, the answers it
had when it started, so `phux upgrade` does not apply a new grant;
`phux doctor` says when one is waiting for a restart.

## Windows (WSL)

The server, panes, config, and agents live inside a WSL 2 distribution
(Ubuntu 22.04 or newer), and you attach with the TUI in Windows Terminal.
There is no native Windows desktop app
([decision](./decisions.md#not-doing)). In an administrator PowerShell, if you have no WSL
yet:

```powershell
wsl --install -d Ubuntu
```

Then, in Ubuntu:

```sh
sudo apt-get install -y curl ca-certificates
curl -fsSL https://phux.sh/install | sh
```

The distribution needs an initialized non-root default user. To also run
`phux` and `phux-mcp` from PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/no-phux/phux/main/scripts/install-windows.ps1 -OutFile install-windows.ps1
.\install-windows.ps1 -Distribution Ubuntu   # a name from wsl --list --quiet
```

 It writes launchers to
`%LOCALAPPDATA%\phux\bin` and adds that to your user `PATH`. Arguments are
Linux paths (`/mnt/c/...`). For a Windows MCP client, call WSL directly:

```json
{
  "command": "wsl.exe",
  "args": ["--distribution", "Ubuntu", "--exec", "sh", "-c", "exec ~/.local/bin/phux-mcp"]
}
```

## Desktop app

The desktop app is [Phux Rune](../clients/rune/README.md) (alpha). It needs
macOS 14 on Apple silicon, or Linux with glibc 2.39, Vulkan, and
`libxkbcommon-x11`. It updates itself.

```sh
curl -fsSL https://phux.sh/install | sh -s -- --rune
```

It installs the CLI only when none is found. [Clients](./clients.md#desktop)
says what it does.

## Containers

[`examples/container/`](../examples/container/Dockerfile) has a Dockerfile
and a one-replica Kubernetes StatefulSet.

```sh
docker build -t phux examples/container
docker run -d --init --name phux -v phux-state:/home/phux/.local/state/phux \
  -v phux-config:/home/phux/.config/phux phux
docker exec -it phux phux
```

`--init` reaps pane processes. The two volumes keep sessions and config, so
after a restart the server starts their programs again.

## Which version do I need?

Use the installer for the part you want. **The version numbers do not need to
match.** The [protocol major](./compatibility.md) determines whether a client
can connect. The server advertises the features it supports.

| What you use | What to check | How it updates |
| --- | --- | --- |
| CLI, server and `phux-mcp` | `phux version` compares the CLI with the running server. GitHub's **Latest** is the numbered CLI release. | Your package manager or `phux update` for an archive install. |
| Phux Rune desktop | **Settings → About & Updates** shows Rune and, when managed, the local CLI. | [Rune's own feed](../clients/rune/UPDATES.md) (`rune-v…`). Switching the CLI to Next does **not** switch Rune. |
| iPhone | Check the app version and build in [TestFlight](https://phux.sh/download/ios). If the public link is unavailable, the site offers an invite request. | TestFlight, not the desktop updater. The native app embeds Rune and has its own version. |
| Android | The native Android app uses its own phux source pin. | Play distribution is separate from iPhone. A mobile FFI zip on GitHub is a developer library, not an app. |
| Phone browser | [Open the web client](https://phux.sh/phone). | No native app to update. `phux-rune --phone` is a desktop preview. |

[Agent integrations](./agents.md) also have their own versions. A change on
`main` is not necessarily in any of these downloads.

## Update

Inspect without installing or starting a server:

```sh
phux version                     # CLI and live server, including protocol
phux channel                     # selected CLI channel, install source and available build
phux update --check --channel stable  # compare without changing channels
```

A label like `0.181.0+next.b7b446c` identifies a build of **Next**. Two
builds with the same package number can be different commits. Older servers
may report only the package number, so it cannot prove which build is running.

For a direct archive install:

```sh
phux update            # install from the saved channel and hand off the server
phux channel next      # switch to a published green main build
phux channel stable    # return to numbered releases
phux update --rollback # restore the saved binaries and their recorded channel
```

For Homebrew, apt, dnf, Cargo or Nix, use that manager instead.
`phux update --check` reports who owns the install. `phux upgrade` hands a
running server to the binary already on disk; it downloads nothing. Use it
after a package manager update or if a handoff needs a retry. A remote server
is updated on its own machine.

## Shell completion

The apt, dnf and AUR packages install completions for bash, zsh and fish
system-wide, and the install script runs `phux completion <shell>
--install` for your login shell. When zsh needs a line in `.zshrc` to
find it, the installer prints that line; it never edits the file. Tab then
offers live sessions and panes for a TARGET, registered hosts for
`--remote`, and theme names, asking the local server with a 300 ms
budget, and never starting one. To install or refresh by hand:

```sh
phux completion zsh --install          # also bash, fish, elvish, nu, powershell
phux completion zsh > ~/.zfunc/_phux   # or print it and place it yourself
phux man | man -l -
```

## Build from source

Install the [platform packages](./development.md#platform-packages), then:

```sh
git clone https://github.com/no-phux/phux && cd phux
cargo install --locked --path crates/phux
cargo install --locked --path crates/phux-mcp
```

A binary run from a checkout uses a separate `dev` profile with its own
socket and state, so it never touches your installed server's sessions.
[Development](./development.md) covers the full setup.

## Uninstall

```sh
phux skill remove          # if you ran phux skill setup
phux agent uninstall-shim  # remove agent shims before deleting their records
phux service uninstall     # if you ran phux service install
phux kill --server         # ends every session
rm ~/.local/bin/phux ~/.local/bin/phux-mcp
rm -rf ~/.config/phux ~/.local/state/phux ~/.local/share/phux
rm -rf ~/Library/Application\ Support/sh.phux   # macOS: phux Server
```

Use `brew uninstall phux`, `sudo apt remove phux`, or `sudo dnf remove phux`
for a package install. Remove `Phux Rune.app` for the desktop app; on
Linux remove `~/.local/bin/phux-rune`, `~/.local/share/phux-rune` and
`~/.local/share/applications/sh.phux.rune.desktop`. On Windows, delete
`phux.ps1` and `phux-mcp.ps1` from `%LOCALAPPDATA%\phux\bin` and take it off
`PATH`. [File locations](./reference/files.md) lists the rest.

## Install errors

- `no phux release for <os>/<arch>`: no build for your platform; see
  [Requirements](#requirements) or [build from source](#build-from-source).
- `checksum mismatch for <file>`: nothing was installed; run the script
  again.
- `phux: command not found`: open a new shell, or add `~/.local/bin` to
  `PATH`.

Anything else: [Troubleshooting](./troubleshooting.md).
