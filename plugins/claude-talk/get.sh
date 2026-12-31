#!/bin/sh
# Gets the program for this machine: `phux plugin install` runs this. It comes
# from a release of this repository, and has to be the one that programs.sha256
# names. One that was built here (see README.md) is kept.
set -eu

cd "$(dirname "$0")"
[ ! -x bin/claude-talk ] || exit 0

case "$(uname -s) $(uname -m)" in
  "Darwin arm64") name=claude-talk-macos-arm64 ;;
  "Linux x86_64") name=claude-talk-linux-x86_64 ;;
  "Linux aarch64") name=claude-talk-linux-arm64 ;;
  *) echo "claude-talk is not built for $(uname -s) on $(uname -m)" >&2; exit 1 ;;
esac
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' phux-plugin.toml)
from=https://github.com/no-phux/phux/releases/download/claude-talk-v$version

mkdir -p bin
trap 'rm -f bin/new' EXIT
curl -fsSL --proto '=https' --max-time 120 -o bin/new "$from/$name"
want=$(sed -n "s/^\([0-9a-f]\{64\}\)  $name\$/\1/p" programs.sha256)
if command -v sha256sum >/dev/null 2>&1; then has=$(sha256sum bin/new); else has=$(shasum -a 256 bin/new); fi
if [ -z "$want" ] || [ "${has%% *}" != "$want" ]; then
  echo "$name of claude-talk $version is not the program that this plugin names" >&2
  exit 1
fi
chmod 755 bin/new
mv -f bin/new bin/claude-talk
