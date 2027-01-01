# What a shell is told of a job that stops itself, without phux. Each child ends after a while.
short() { perl -e 'alarm shift; exec @ARGV' 4 "$@"; echo "  ended with $?"; }
kid='(sleep 8; kill -9 $$) >/dev/null 2>&1 & kill -SIG $$; exit 7'
for how in STOP TSTP; do
    this=$(printf '%s' "$kid" | sed "s/SIG/$how/")
    echo "perl, $how:"
    short perl -e 'use POSIX; my $c = fork; if (!$c) { setpgrp; exec "/bin/sh", "-c", shift } my $r = waitpid($c, 2); printf "  %s, %x\n", $r == $c ? "told" : $r, ${^CHILD_STATUS_NATIVE}' "$this"
    for shell in /bin/bash /bin/dash /bin/zsh /bin/ksh; do
        [ -x "$shell" ] || continue
        echo "$shell, $how:"
        KID=$this short "$shell" -c 'set -m; sh -c "$KID"; echo "  it said $?"' </dev/null 2>&1
        echo "$shell, $how, at a terminal:"
        KID=$this short script -q /dev/null "$shell" -c 'set -m; sh -c "$KID"; echo "  it said $?"' </dev/null 2>&1 | tr -d '\r\004\010'
    done
done
