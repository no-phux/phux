#!/bin/sh
# Installs the phux plugin into the OpenCode (Rune) desktop app's plugin folder:
#
#   sh scripts/install.sh            # copy plugin/ to <data>/plugins/phux
#   sh scripts/install.sh --remove   # take it out again
#
# <data> is the app's data folder: `rune-opencode` under ~/Library/Application Support on macOS
# and under ${XDG_DATA_HOME:-~/.local/share} on Linux. Stable and beta builds keep their own
# (`rune-opencode.stable`, `rune-opencode.beta`), so every one that exists gets the plugin. Set
# RUNE_DATA_DIR to name one folder instead. The app asks before it first runs the plugin, and
# again whenever these files change.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
if [ "$(uname -s)" = "Darwin" ]; then
    base="$HOME/Library/Application Support"
else
    base="${XDG_DATA_HOME:-$HOME/.local/share}"
fi

place() {
    target="$1/plugins/phux"
    if [ "$remove" = 1 ]; then
        rm -rf "$target"
        echo "removed $target"
        return
    fi
    # A fresh copy, so no file of an older version stays behind.
    rm -rf "$target"
    mkdir -p "$target"
    for file in plugin.toml app.js init.js model.js priority.js view.js; do
        cp "$here/plugin/$file" "$target/$file"
    done
    echo "installed $target"
}

remove=0
[ "${1:-}" = "--remove" ] && remove=1

if [ -n "${RUNE_DATA_DIR:-}" ]; then
    place "$RUNE_DATA_DIR"
    exit 0
fi

found=0
for name in rune-opencode rune-opencode.stable rune-opencode.beta; do
    if [ -d "$base/$name" ]; then
        place "$base/$name"
        found=1
    fi
done
if [ "$found" = 0 ]; then
    echo "no OpenCode (Rune) data folder under $base: start the app once, or set RUNE_DATA_DIR" >&2
    exit 1
fi
[ "$remove" = 1 ] || echo "restart OpenCode and answer its \"Enable plugin\" prompt"
