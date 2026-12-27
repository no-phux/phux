# For whole.sh: which keys a program in a pane gets on a Mac. keys.sh is the same for Linux.
got_size() { wc -c <"$home/got" | tr -d " "; }
# KEY WANT: the bytes, as hex.
gives() {
  local before now='' _
  before="$(got_size)"
  act chord "$1"
  for _ in $(seq 20); do now="$(tail -c "+$((before + 1))" "$home/got" | od -An -tx1 | tr -d ' \n')"; [ "$now" = "$2" ] && break; sleep 0.05; done
  if [ "$now" = "$2" ]; then echo "ok    $mode: $1"; else echo "FAIL  $mode: $1: got '$now', not '$2'"; failed=1; fi
}
keys() {
  local n=1 letter key want
  : >"$home/got"
  printf '%s\n' "echo \$\$ >'$home/reader'" "exec cat >'$home/got'" >"$home/reader.sh"
  act type "stty raw -echo -iexten; sh '$home/reader.sh'; stty sane"
  act chord return
  sleep 1
  for letter in a b c d e f g h i j k l m n o p q r s t u v w x y z; do
    gives "ctrl-$letter" "$(printf %02x "$n")"
    n=$((n + 1))
  done
  while read -r key want; do gives "$key" "$(printf '%b' "$want" | od -An -tx1 | tr -d ' \n')"; done <<'KEYS'
repeat-a aaaa
repeat-j jjjj
repeat-shift-e EEEE
repeat-left \x1b[D\x1b[D\x1b[D\x1b[D
ctrl-space \x00
ctrl-[ \x1b
ctrl-] \x1d
ctrl-backslash \x1c
ctrl-/ \x1f
tab \t
shift-tab \x1b[Z
ctrl-tab \x1b[27;5;9~
escape \x1b
backspace \x7f
f1 \x1bOP
f5 \x1b[15~
f10 \x1b[21~
f12 \x1b[24~
home \x1b[H
end \x1b[F
pageup \x1b[5~
pagedown \x1b[6~
delete \x1b[3~
shift-up \x1b[1;2A
KEYS
  if kill -0 "$pid"; then result 0 "no key ended the app"; else result 1 "no key ended the app"; fi
  # No key ends it, as each one is a byte to it.
  kill "$(cat "$home/reader")"
  sleep 1
}
