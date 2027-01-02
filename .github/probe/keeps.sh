# What a published phux hands over at `phux upgrade`, with made-up sessions, in a home of its own: keeps.sh PHUX FILE
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# A socket's name is short on a Mac, and a folder below /tmp can't be shared there.
own=$(mktemp -d "$HOME/.keeps.XXXXXX")
mkdir -p "$own/bin" "$own/home/notes" "$own/run" "$own/tmp"
chmod 700 "$own/run"
echo "made up" >"$own/home/notes/one.txt"
cp "$1" "$own/bin/phux"
cp "$1" "$own/bin/real"
cd "$own/home"
alone() { env -i HOME="$own/home" XDG_RUNTIME_DIR="$own/run" TMPDIR="$own/tmp" PHUX_SOCKET="$own/run/phux2.sock" PATH=/usr/bin:/bin \
    SHELL=/bin/sh PS1='$ ' TERM=xterm-256color LANG=en_US.UTF-8 "$@"; }
p() { alone "$own/bin/phux" "$@"; }
env -i HOME="$own/home" XDG_RUNTIME_DIR="$own/run" TMPDIR="$own/tmp" PHUX_SOCKET="$own/run/phux2.sock" PATH=/usr/bin:/bin \
    SHELL=/bin/sh PS1='$ ' TERM=xterm-256color LANG=en_US.UTF-8 "$own/bin/phux" server >"$own/log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true; cat "$own/log" | tail -5; rm -rf "$own"' EXIT
for _ in $(seq 50); do p ls >/dev/null 2>&1 && break; sleep 0.2; done
p new --json -s colors -- /bin/sh -c 'printf "\033[31mred\033[0m\n"; i=1; while [ $i -le 200 ]; do echo $i; i=$((i+1)); done; exec sleep 600' >/dev/null
p new --json -s screen -- /bin/sh -c 'printf "before\n\033[?1049h\033[Hfull screen"; exec sleep 600' >/dev/null
p new --json -s open -- /bin/sh -c 'printf "no line end"; exec sleep 600' >/dev/null
p share create "$own/home/notes"
p chat new plan
p chat send plan -m "made up"
sleep 2
p ls
cc -O2 -Wall -DREAL="\"$own/bin/real\"" -DKEPT="\"$own/kept\"" -o "$own/stand-in" "$here/passes_on.c"
mv "$own/stand-in" "$own/bin/phux"
p upgrade
sleep 1
echo "after it:"
p ls
p snapshot colors | tail -2
head -c 16 "$own/kept"; echo
for words in red 200 "full screen" "no line end" phux.chat; do LC_ALL=C grep -aq "$words" "$own/kept" && echo "it has: $words" || echo "not in plain words: $words"; done
wc -c "$own/kept"
cp "$own/kept" "$2"
