#!/bin/sh
# What `phux omarchy` does: `setup` puts phux into an Omarchy desktop, `remove` takes it out, `status` says what is in
# place, `keys` lists the keys. A file is phux's own, or has a marked block of phux's and the rest is its owner's.
set -u
LC_ALL=C
export LC_ALL
cd "$(dirname "$0")/.." || exit 1

phux=${PHUX_BIN:-phux}
# shellcheck disable=SC2088
theme='~/.local/state/omarchy/current/theme/colors.toml'
begins='>>> phux: managed by `phux omarchy setup`; `phux omarchy remove` deletes it'
ends='<<< phux'
tmp=
new=

say() { printf '%s\n' "$*"; }
fail() { printf 'phux: error: %s\n' "$*" >&2; exit 1; }
misused() { printf 'phux: error: %s\n  hint: %s\n' "$1" "$2" >&2; exit 2; }
# A file that was begun goes away however this ends.
tidy() { [ -z "$new" ] || rm -f "$new"; }

# Where phux's block stands in FILE, as its first and last line, or nothing.
span() { # FILE COMMENT
  [ -e "$1" ] || return 0
  [ -f "$1" ] && [ -r "$1" ] || fail "could not read $1"
  awk -v b="$2 $begins" -v e="$2 $ends" '
    { sub(/\r+$/, "") }
    $0 == b { if (open) { lost = open; exit } open = NR }
    $0 == e && open { if (!first) { first = open; last = NR } open = 0 }
    END { if (lost) open = lost; if (open) { print open; exit 3 } if (first) print first, last }' "$1" > "$tmp/span" ||
    fail "$1: phux's block that begins at line $(cat "$tmp/span") has no end (\`$2 $ends\`); put that line back or take the block out, then run this again"
  cat "$tmp/span"
}

block() { # COMMENT BODY
  say "$1 $begins"
  cat "$2"
  say "$1 $ends"
}

# FILE with the block in place of the one it has, or behind all else.
with_block() { # FILE COMMENT BODY
  at=$(span "$1" "$2") || exit 1
  if [ -n "$at" ]; then
    head -n $((${at% *} - 1)) "$1"
    block "$2" "$3"
    tail -n +$((${at#* } + 1)) "$1"
    return
  fi
  if [ -s "$1" ]; then
    cat "$1"
    [ -z "$(tail -c 1 "$1")" ] || echo
    echo
  fi
  block "$2" "$3"
}

# The same for a JSON object with comments: a new block goes just inside of it. Its rows end in commas, which Omarchy
# forgives before `}`, so the last row of its owner needs none.
with_rows() { # FILE BODY
  at=$(span "$1" //) || exit 1
  if [ -n "$at" ]; then with_block "$1" // "$2"; return; fi
  brace=
  [ ! -s "$1" ] || brace=$(awk '!/^[[:space:]]*\/\// && (at = index($0, "{")) { print seen + at; exit } { seen += length($0) + 1 }' "$1")
  if [ -z "$brace" ]; then
    # What is there is no object, and is not phux's to throw away.
    [ -z "$(tr -d '[:space:]' < "$1" 2>/dev/null)" ] || fail "$1: no \`{\` to put phux's rows behind"
    echo '{'
    block // "$2"
    echo '}'
    return
  fi
  head -c "$brace" "$1"
  echo
  block // "$2"
  # The rest of that line, without its end when nothing else is left of it.
  skip=$((brace + 1))
  [ -n "$(tail -c +"$skip" "$1" | head -c 1)" ] || skip=$((skip + 1))
  tail -c +"$skip" "$1"
}

# FILE without the block and the blank line before it.
without_block() { # FILE COMMENT FIRST-AND-LAST
  before=$((${3% *} - 1))
  if [ "$before" -gt 1 ] && [ "$(sed -n "${before}p" "$1" | wc -c)" = 1 ]; then before=$((before - 1)); fi
  head -n "$before" "$1"
  tail -n +$((${3#* } + 1)) "$1"
}

# Writes all of it or nothing. A link stays one: what it leads to is written.
write() { # FILE FROM
  mkdir -p "$(dirname "$1")" || exit 1
  to=$(readlink -f "$1") && [ -n "$to" ] && [ ! -d "$to" ] || fail "could not write $1"
  if cmp -s "$2" "$to"; then return; fi
  new=$(dirname "$to")/.phux-omarchy.$$
  (set -C && : > "$new") || { new=; exit 1; }
  { [ ! -e "$to" ] || cp -p "$to" "$new"; } && cat "$2" > "$new" && mv -f "$new" "$to" || fail "could not write $1"
  new=
}

# Fills in the program. Omarchy, Hyprland and a shell all read its path, so it has none of their signs in it.
filled() { sed "s|{PHUX}|$command|g" "$1"; }

places() {
  [ -n "${HOME:-}" ] || fail 'HOME is not set'
  data=${XDG_DATA_HOME:-$HOME/.local/share}/phux
  layer=$data/distros/omarchy/omarchy.toml
  hook=$HOME/.config/omarchy/hooks/theme-set.d/phux
  hypr=$HOME/.config/hypr
  menu=$HOME/.config/omarchy/extensions/omarchy-menu.jsonc
  kind=
  mark='#'
  if [ -f "$hypr/hyprland.lua" ]; then kind=lua mark=--; elif [ -f "$hypr/hyprland.conf" ]; then kind=conf; fi
  config=$("$phux" config path) || exit 1
}

here() { [ -n "${OMARCHY_PATH:-}" ] || [ -d "$HOME/.local/share/omarchy" ]; }

# The distro that the config names, and whether that is phux's layer for Omarchy.
distro() {
  distro=$("$phux" config distro current) || exit 1
  [ "$distro" != off ] || distro=
  is_ours=
  if [ -n "$distro" ] && [ -e "$layer" ] && [ "$(readlink -f "$distro")" = "$(readlink -f "$layer")" ]; then is_ours=1; fi
}

# What the layer stands on: the distro from before `setup`.
base_of() { sed -n "s/^extends = \[\"\(.*\)\"\]\$/\1/p; s/^extends = \['\(.*\)'\]\$/\1/p" "$1" | head -n 1; }

# `none`, `omarchy` or `other`: what the theme follows now.
theme_now() {
  themes=$("$phux" theme list --json) || exit 1
  chosen=$(say "$themes" | sed -n 's/^  "active": "\(.*\)",$/\1/p; s/^  "file": "\(.*\)",$/\1/p')
  case $chosen in
    '') echo none ;;
    "$theme" | "$HOME${theme#\~}") echo omarchy ;;
    *) echo other ;;
  esac
}

make_texts() {
  command=$(command -v "$phux") || command=phux
  case $command in *[!A-Za-z0-9/._+-]*) command=phux ;; esac
  base=$distro
  [ -z "$is_ours" ] || base=$(base_of "$layer")
  {
    if [ -n "$base" ]; then
      quote='"'
      case $base in *[\"\\]*) quote="'" ;; esac
      case $base in *"'"*) [ "$quote" = '"' ] || fail "the path of your distro has signs that phux can not write down: $base" ;; esac
      say '# The distro selected before `phux omarchy setup`.'
      say "extends = [$quote$base$quote]"
      echo
    fi
    cat omarchy.toml
  } > "$tmp/layer" || exit 1
  filled theme-hook > "$tmp/hook"
  if [ -n "$kind" ]; then
    for one in bindings autostart; do
      filled "hypr/$one.$kind" > "$tmp/$one.body"
      with_block "$hypr/$one.$kind" "$mark" "$tmp/$one.body" > "$tmp/$one" || exit 1
    done
  fi
  if [ -d "$(dirname "$menu")" ]; then
    filled menu.rows > "$tmp/menu.body"
    with_rows "$menu" "$tmp/menu.body" > "$tmp/menu" || exit 1
  fi
}

put() { # FILE FROM WHAT
  if [ -n "$dry" ]; then say "would write $1  ($3)"; return; fi
  write "$1" "$2"
  say "wrote $1  ($3)"
}

put_desktop() {
  put "$hook" "$tmp/hook" 'repaint phux when the Omarchy theme changes'
  [ -n "$dry" ] || chmod 755 "$hook" || exit 1
  if [ -n "$kind" ]; then
    put "$hypr/bindings.$kind" "$tmp/bindings" 'Super+Ctrl+Return opens phux, Super+Ctrl+K lists its keys'
    put "$hypr/autostart.$kind" "$tmp/autostart" 'start the phux server with the desktop session'
  fi
  [ ! -e "$tmp/menu" ] || put "$menu" "$tmp/menu" 'Omarchy menu: Install > AI > Phux, Learn > Phux'
}

say_theme() {
  if [ "$follows" = other ]; then
    say "kept the theme your config selects; \`phux theme set --file $theme\` follows Omarchy's"
  elif [ -n "$dry" ] && [ "$follows" = none ]; then say "would follow the Omarchy theme ($theme)"
  else say "phux follows the Omarchy theme ($theme)"; fi
}

setup() {
  here || fail 'Omarchy is not installed for this user (no $OMARCHY_PATH or ~/.local/share/omarchy)'
  follows=$(theme_now) || exit 1
  distro
  make_texts
  if [ -n "$dry" ]; then
    put "$layer" "$tmp/layer" 'Omarchy key and theme layer'
    put_desktop
    say "would select the omarchy distro in $config"
    say_theme
    return
  fi
  # The config is first: phux checks all of it, and when it says no the desktop is as it was.
  write "$layer" "$tmp/layer"
  "$phux" config distro use "$layer" > /dev/null || exit 1
  say "selected the omarchy distro in $config"
  if [ "$follows" = none ]; then "$phux" theme set --file "$theme" > /dev/null || exit 1; fi
  say_theme
  put_desktop
  [ -n "$kind" ] || say "no Hyprland config in $hypr; skipped the desktop keys"
  finish
  say 'Press Super+Ctrl+Return for phux, and Super+Ctrl+K for its keys.'
}

take() { # FILE COMMENT WHAT
  at=$(span "$1" "$2") || exit 1
  [ -n "$at" ] || return 0
  name=$tmp/without-$(basename "$1")
  if [ -n "$writes" ]; then put "$1" "$name" "$3"; else without_block "$1" "$2" "$at" > "$name" && found=1; fi
}

take_file() { # FILE WHAT
  [ -e "$1" ] || return 0
  found=1
  if [ -z "$writes" ]; then return; fi
  if [ -n "$dry" ]; then say "would delete $1  ($2)"; return; fi
  rm -f "$1" || exit 1
  say "deleted $1  ($2)"
}

# Without `writes` it only looks, so that nothing has changed when something can not be taken out.
take_all() {
  if [ -n "$kind" ]; then
    take "$hypr/bindings.$kind" "$mark" 'phux desktop keys'
    take "$hypr/autostart.$kind" "$mark" 'phux server autostart'
  fi
  take "$menu" // 'phux Omarchy menu rows'
  take_file "$hook" 'theme-set hook'
  take_file "$layer" 'Omarchy layer'
}

restore_config() {
  if [ -n "$is_ours" ]; then
    if [ -n "$dry" ]; then say 'would restore your previous distro selection'; else
      base=$(base_of "$layer")
      if [ -n "$base" ]; then
        "$phux" config distro use "$base" > /dev/null || exit 1
        say "restored the $base distro"
      else
        "$phux" config distro off > /dev/null || exit 1
        say 'deselected the omarchy distro'
      fi
    fi
  fi
  [ "$follows" = omarchy ] || return 0
  if [ -n "$dry" ]; then say 'would stop following the Omarchy theme'; return; fi
  "$phux" theme off --file > /dev/null || exit 1
  say 'phux no longer follows the Omarchy theme'
}

remove() {
  found='' writes=''
  take_all
  follows=$(theme_now) || exit 1
  distro
  if [ -z "$found$is_ours" ] && [ "$follows" != omarchy ]; then
    say 'phux is not set up for Omarchy; nothing to remove'
    return
  fi
  restore_config
  writes=1
  take_all
  [ -z "$dry" ] || return 0
  rmdir "$(dirname "$layer")" 2>/dev/null
  finish
}

# Neither is a failure when it is not there: the files are in place for the next start.
finish() {
  if "$phux" config reload > /dev/null 2>&1; then say 'reloaded attached phux clients'; fi
  [ -n "$kind" ] && [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ] && hyprctl reload > /dev/null 2>&1 || return 0
  say 'reloaded Hyprland'
  errors=$(hyprland_errors)
  [ -z "$errors" ] || printf 'Hyprland reports errors in its config:\n%s\n' "$errors" >&2
}

# The lines that name a file of the config. Hyprland also keeps a call that failed there, which says nothing of it.
hyprland_errors() {
  [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ] || return 0
  hyprctl configerrors 2> /dev/null > "$tmp/errors" && grep -e '\.lua:' -e '\.conf' "$tmp/errors"
}

has_block() { [ -n "$(span "$1" "$2")" ]; }

status() {
  follows=$(theme_now) || exit 1
  distro
  errors=$(hyprland_errors)
  lacks=
  checks=
  here; check omarchy $?
  [ -n "$is_ours" ]; check distro $?
  [ "$follows" = omarchy ]; check theme $?
  [ -f "$hook" ]; check theme_hook $?
  [ -n "$kind" ] && has_block "$hypr/bindings.$kind" "$mark"; check desktop_keys $?
  [ -n "$kind" ] && has_block "$hypr/autostart.$kind" "$mark"; check autostart $?
  has_block "$menu" //; check menu $?
  # Setup can not mend what somebody else wrote there.
  was=$lacks
  [ -z "$errors" ]; check hyprland_config $?
  if [ -n "$json" ]; then
    printf '{\n  "schema_version": 1,\n  "checks": {%s\n  }\n}\n' "${checks#,}"
    return
  fi
  [ -z "$errors" ] || printf 'Hyprland reports errors in its config:\n%s\n' "$errors"
  [ -z "$was" ] || say '`phux omarchy setup` puts the missing pieces in place.'
}

check() { # NAME CODE
  sign='✓' is=true
  [ "$2" = 0 ] || sign='✗' is=false lacks=1
  checks="$checks,
    \"$1\": $is"
  [ -n "$json" ] || say "$sign $1"
}

quoted() { tr '\001-\011\013-\037' ' ' | sed 's/\\/\\\\/g; s/"/\\"/g'; }

# The sentences as one document, or what went wrong as the one that every command of phux has for it.
as_json() {
  (trap tidy EXIT; trap 'exit 130' HUP INT TERM; "$action") > "$tmp/said" 2> "$tmp/wrong"
  code=$?
  if [ $code = 0 ]; then
    cat "$tmp/wrong" >&2
    printf '{\n  "schema_version": 1,\n  "command": "omarchy %s",\n  "ok": true,\n  "lines": [\n' "$action"
    quoted < "$tmp/said" | awk '{ sub(/[[:space:]]+$/, "") } $0 != "" { if (any) print any ","; any = "    \"" $0 "\"" } END { print any }'
    printf '  ]\n}\n'
    return
  fi
  message=$(sed -n 's/^phux: error: //p' "$tmp/wrong" | quoted | awk '{ printf "%s%s", (NR > 1 ? "; " : ""), $0 }')
  remedy=$(sed -n 's/^ *hint: //p' "$tmp/wrong" | quoted | awk '{ printf "%s%s", (NR > 1 ? "\\n" : ""), $0 }')
  printf '{"schema_version":1,"error":{"code":"cli_error","message":"%s"},"remedy":"%s","exit_code":%s}\n' \
    "${message:-the command failed}" "${remedy:-fix what the message names and retry; \`phux doctor\` checks the install}" "$code" >&2
  exit "$code"
}

action=${1:-}
dry='' json=''
case $action in
  setup | remove) takes='--dry-run --json' ;;
  status) takes=--json ;;
  keys) takes= ;;
  *) misused "no such action: $action" 'it is one of setup, status, remove, keys' ;;
esac
shift
for word; do
  case $word in
    --help | -h) say "Usage: phux omarchy $action${takes:+ [$(say "$takes" | sed 's/ /] [/')]}"; exit 0 ;;
  esac
  case " $takes " in *" $word "*) ;; *) misused "unexpected argument '$word'" "phux omarchy $action takes ${takes:-nothing more}" ;; esac
  case $word in --dry-run) dry=1 ;; --json) json=1 ;; esac
done
[ "$action" != keys ] || exec "$phux" config keys --titles

tmp=$(mktemp -d "${TMPDIR:-/tmp}/phux-omarchy.XXXXXX") || exit 1
trap 'tidy; rm -rf "$tmp"' EXIT
trap 'exit 130' HUP INT TERM
places
if [ -n "$json" ] && [ "$action" != status ]; then as_json; else "$action"; fi
