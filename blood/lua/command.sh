#!/bin/sh
# rex: the commands of Rex that its plugins run, on phux. phux writes this file, with PHUX as the way to itself, and
# command.lua beside it. Lua finds both through REX_BIN_DIR.
PHUX=${PHUX:-phux}

die() { printf 'rex: %s\n' "$*" >&2; exit 2; }

# What comes before the command. -S names a server of Rex; here it is always the one that phux uses.
while [ "$#" -gt 0 ]; do
  case $1 in
    -S | --server | -C | --client | --timeout | --color) [ "$#" -gt 1 ] || die "$1 needs a value"; shift 2 ;;
    -S* | -C* | --server=* | --client=* | --timeout=* | --color=* | --autostart | --autostart=*) shift ;;
    *) break ;;
  esac
done
[ "$#" -gt 0 ] || die "no command"

if [ "$1" = do ]; then
  shift
  exec "$PHUX" lua "do" "$@"
fi

# A word as it is, whatever it looks like: `=` and what follows is text and never a number.
n=0
for word; do
  shift
  n=$((n + 1))
  set -- "$@" "a$n=:$word"
done
exec "$PHUX" lua "do" --all "$(dirname -- "$0")/command.lua" "$@"
