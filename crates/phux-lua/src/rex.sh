#!/bin/sh
# rex: the Rex command-line calls that Rex plugins make, run on phux.
#
# phux writes this file with PHUX set to its own binary, and Lua finds it
# through REX_BIN_DIR. It covers what plugins run from their helper
# scripts: focus, send, block capture, and do. Anything else exits 2.
PHUX=${PHUX:-phux}

# -S names a Rex server; phux uses the server Lua is attached to.
while [ "$#" -gt 0 ]; do
  case $1 in
    -S) shift 2 ;;
    -S*) shift ;;
    *) break ;;
  esac
done

die() {
  printf 'rex: %s\n' "$*" >&2
  exit 2
}

# The value after -b, wherever it comes before the text.
block=
take_block() {
  while [ "$#" -gt 0 ]; do
    case $1 in
      -b | --block) block=$2; shift 2 ;;
      --block=*) block=${1#--block=}; shift ;;
      *) shift ;;
    esac
  done
}

# Seconds from Rex's durations: 90, 90s, 30m, 2h.
seconds() {
  case $1 in
    *h) echo $((${1%h} * 3600)) ;;
    *m) echo $((${1%m} * 60)) ;;
    *s) echo "${1%s}" ;;
    *) echo "$1" ;;
  esac
}

[ "$#" -gt 0 ] || die "no command"
command=$1
shift
case $command in
  focus)
    # phux keeps focus in each client, and a float hands focus back when it
    # closes; focus succeeds when the pane is there.
    [ -n "$1" ] || die "focus: no pane given"
    exec "$PHUX" lua "do" -e '
      local b = tostring(rex.args.b)
      assert(rex.call("session.describe_block", { block_id = b }), b .. " is gone")
    ' b="$1" >/dev/null
    ;;
  send)
    text=
    while [ "$#" -gt 0 ]; do
      case $1 in
        -b | --block) block=$2; shift 2 ;;
        --block=*) block=${1#--block=}; shift ;;
        --) shift; text=$*; break ;;
        *) text=$*; break ;;
      esac
    done
    [ -n "$block" ] || die "send: no pane given (-b)"
    printf '%s' "$text" | exec "$PHUX" lua "do" -e '
      local data = io.read("*a")
      local ok, err = rex.block.call("com.superlogical.terminal", "write",
        { block_id = tostring(rex.args.b), data = data })
      assert(ok, tostring(err))
    ' b="$block" >/dev/null
    ;;
  block)
    [ "$1" = capture ] || die "block ${1:-}: not available on phux"
    shift
    take_block "$@"
    [ -n "$block" ] || die "block capture: no pane given (-b)"
    exec "$PHUX" lua "do" -e '
      local r, err = rex.block.call("com.superlogical.terminal", "format",
        { block_id = tostring(rex.args.b), format = "text", unwrap = true })
      assert(r, tostring(err))
      io.write(r.content or "")
    ' b="$block"
    ;;
  do)
    set -- "$@" --end--
    while [ "$1" != --end-- ]; do
      case $1 in
        --for) set -- "$@" --for "$(seconds "$2")"; shift 2 ;;
        --for=*) set -- "$@" --for "$(seconds "${1#--for=}")"; shift ;;
        *) set -- "$@" "$1"; shift ;;
      esac
    done
    shift
    exec "$PHUX" lua "do" "$@"
    ;;
  *)
    die "$command: not available on phux"
    ;;
esac
