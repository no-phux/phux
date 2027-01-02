---
group: start
order: 1
slug: installation
nav: Install
---

# Install

One command puts phux on a Mac with Apple silicon, on Linux, or on Windows
through WSL. There is no account to make.

```sh
curl -fsSL https://phux.sh/install | sh
```

Prefer Homebrew?

```sh
brew install no-phux/tap/phux
```

## Check it

Open a new terminal and run:

```sh
phux doctor
```

It goes through your setup line by line and tells you how to fix anything that's
wrong. A `!` is a suggestion; you can start without it.

**`phux: command not found`?** Open one more new terminal. If that doesn't help,
add `~/.local/bin` to your `PATH`.

## Desktop app

If you like a real app around your terminals, there's one for macOS 14.4 or
later and for Linux:

```sh
curl -fsSL https://phux.sh/install | sh -s -- --app
```

It shows the same sessions as the `phux` command, and `phux update`
brings the newest of both.

On a Mac you can have it from Homebrew too. It brings `phux` along, and
`brew upgrade` brings the newest of both:

```sh
brew install --cask no-phux/tap/phux
```

<a id="windows-wsl"></a>

## On Windows

phux lives inside WSL 2, and you use it from Windows Terminal. In PowerShell as
administrator, if you don't have WSL yet:

```powershell
wsl --install -d Ubuntu
```

Then open Ubuntu and run the install command at the top of this page.
[Using it from PowerShell](./install-options.md#windows-wsl).

<a id="update"></a>

## Later

```sh
phux update
```

Your terminals keep running while it updates. If you installed with Homebrew, use
`brew upgrade phux`, then `phux upgrade`.

## Next

[Your first session](./getting-started.md) takes two minutes.

## Looking for something?

The details live in [Install options](./install-options.md):

- <a id="requirements"></a>[Which systems it runs on](./install-options.md#requirements)
- <a id="install-script"></a>[What the install script does](./install-options.md#install-script)
- <a id="linux-package-repositories"></a>[apt and dnf](./install-options.md#linux-package-repositories)
  <a id="homebrew"></a>
- <a id="nix"></a>[Nix](./install-options.md#nix)
- <a id="macos-permissions"></a>[macOS permissions](./install-options.md#macos-permissions)
- <a id="containers"></a>[Containers](./install-options.md#containers)
- <a id="which-version-do-i-need"></a>[Versions and channels](./install-options.md#which-version-do-i-need)
- <a id="shell-completion"></a>[Tab completion](./install-options.md#shell-completion)
- <a id="build-from-source"></a>[Build from source](./install-options.md#build-from-source)
- <a id="uninstall"></a>[Uninstall](./install-options.md#uninstall)
- <a id="install-errors"></a>[Install errors](./install-options.md#install-errors)

phux sends no telemetry. It does check GitHub for updates;
[here is everything it connects to](./privacy.md).
