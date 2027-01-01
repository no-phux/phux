# What is told of a child that stops itself, without phux.
short() { perl -e 'alarm shift; exec @ARGV' 4 "$@"; echo "  (ended with $?)"; }
for how in STOP TSTP; do
    echo "perl waits for a child that gets $how:"
    short perl -e 'use POSIX; my $c = fork; if (!$c) { setpgrp; kill shift, $$; exit 7 } my $r = waitpid($c, 2); printf "  wait says %s, %x\n", $r == $c ? "it" : $r, ${^CHILD_STATUS_NATIVE}; kill "KILL", $c' "$how"
    echo "perl waits for a shell that sends itself $how:"
    short perl -e 'use POSIX; my $c = fork; if (!$c) { setpgrp; exec "/bin/sh", "-c", "kill -" . shift . " \$\$; exit 7" } my $r = waitpid($c, 2); printf "  wait says %s, %x\n", $r == $c ? "it" : $r, ${^CHILD_STATUS_NATIVE}; kill "KILL", $c' "$how"
done
for shell in /bin/bash /bin/sh /bin/dash /bin/zsh /bin/ksh; do
    [ -x "$shell" ] || continue
    for job in 'set -m; sh -c "kill -STOP \$\$; exit 7"; echo "  it said $?"; kill -9 %1' 'set -m; sh -c "kill -TSTP \$\$; exit 7"; echo "  it said $?"; kill -9 %1' 'set -m; sh -c "sleep 1; kill -STOP \$\$; exit 7"; echo "  it said $?"; kill -9 %1' 'set -m; sh -c "kill -STOP \$\$; exit 7" & wait $!; echo "  it said $?"; kill -9 %1'; do
        echo "$shell -c '$job'"
        short "$shell" -c "$job" </dev/null 2>&1
        short script -q /dev/null "$shell" -c "$job" </dev/null 2>&1
    done
done
