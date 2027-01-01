#!/bin/sh
# What the shell of this computer does with a job that stops itself. Only for port/mac-try.
job='set -m; env "$@"; echo "ended with $?"; jobs -l; kill -0 %%; echo "there: $?"; n=0; while [ $n -lt 3 ] && kill -0 %% 2>/dev/null; do n=$((n + 1)); fg; echo "fg said $?"; done; echo over'
for err in tty file; do
    echo "--- stderr is the $err"
    [ "$err" = tty ] && to= || to=' 2>/tmp/stops.err'
    printf '%s\n' "$job" >/tmp/stops.job
    perl -e 'alarm 10; exec @ARGV' script -q /dev/null /bin/sh -c "exec /bin/sh -c \"\$(cat /tmp/stops.job)\" /bin/sh sh -c 'echo first; kill -STOP \$\$; echo second; exit 7'$to" </dev/null &
    it=$!
    sleep 5
    ps -axo pid,ppid,pgid,tpgid,stat,tty,command | grep "[s]econd" | cut -c1-150
    shell=$(ps -axo pid,command | awk '$2 == "/bin/sh" && /set -m/ && !/awk/ { print $1; exit }')
    [ -z "$shell" ] || sudo sample "$shell" 1 -file /dev/stdout 2>&1 | sed -n '/Call graph/,/Total number/p' | head -40
    wait "$it"
    echo "it ended with $?"
    [ "$err" = tty ] || cat /tmp/stops.err
done
rm -f /tmp/stops.job /tmp/stops.err
