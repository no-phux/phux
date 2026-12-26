#!/bin/bash
# Updates the published phux at OLD_DIR to a new one and back, in a throwaway HOME, with a key made here.
# usage: mcp-update.sh OLD_DIR(phux, phux-mcp) NEW_DIR(phux) NEW_COMMIT(40 digits) REPO   (needs minisign, jq)
set -uo pipefail; umask 022
old=$1 newbin=$2 sha=$3 repo=$4
mac=0 t=x86_64-unknown-linux-gnu; [ "$(uname)" = Linux ] || { mac=1 t=aarch64-apple-darwin; }
ms=${MINISIGN:-minisign}
W=$(mktemp -d /tmp/updp.XXXX); W=$(cd "$W" && pwd -P); trap 'for p in ${pids:-}; do kill $p 2>/dev/null; done; rm -rf "${W:?}"' EXIT; pids=
ok() { if "${@:2}"; then echo "ok    $1"; else echo "FAIL  $1"; fi; }
mkdir -p $W/{served,tools,home/.local/bin,run,new}; chmod 700 $W/run
# Keys of minisign 2 are of a kind that phux does not read; -E asks for the old kind.
{ $ms -G -E -W -f -p $W/key.pub -s $W/key >/dev/null 2>&1 || $ms -G -W -f -p $W/key.pub -s $W/key >/dev/null; }; key=$(tail -n1 $W/key.pub)
patch() { LC_ALL=C K="$key" perl -pe 's/RWTJVmT0UFkQn2Zw1mG2cIcm5O\/9kLuffefLpHw3vwhWAxgn\/gcsoxiX/$ENV{K}/g' "$1" >"$2"; chmod 755 "$2"; [ $mac -eq 0 ] || codesign --force --sign - "$2" 2>/dev/null; LC_ALL=C grep -aqF "$key" "$2" || echo "FAIL no key in $2"; }
bin=$W/home/.local/bin
patch $old/phux $bin/phux; cp $old/phux-mcp $bin/; echo blood >$bin/.phux-channel
patch $newbin/phux $W/new/phux
bash $repo/packaging/pack-release.sh --id blood.$sha --target $t --bin-dir $W/new --out-dir $W/served >$W/pack.log 2>&1 || cat $W/pack.log
f=phux-blood.$sha-$t.tar.gz
tar -tvzf $W/served/$f
jq --arg s $sha --arg d "$(cut -c1-64 $W/served/$f.sha256)" --arg t $t --arg f $f '.products.phux |= (.sha=$s | .artifacts={($t):{name:$f,sha256:$d,url:"https://github.com/no-phux/phux/releases/download/blood/\($f)"}}) | .generated_at="2026-12-25T23:59:00Z"' $repo/packaging/release-manifest/blood.json >$W/served/blood.json
for x in $W/served/$f.sha256 $W/served/blood.json; do $ms -S -H -s $W/key -m $x -x $x.minisig </dev/null >/dev/null; done
cat >$W/tools/curl <<'C'
#!/bin/sh
out=- url=
while [ "$#" -gt 0 ]; do case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac; shift; done
file="$SERVED/${url##*/}"
[ -f "$file" ] || { echo "curl: (22) The requested URL returned error: 404 $url" >&2; exit 22; }
if [ "$out" = - ]; then cat "$file"; else cp "$file" "$out"; fi
C
chmod 755 $W/tools/curl
cat >$W/env.sh <<E
for n in \$(env | sed -nE 's/^((PHUX|XDG|DBUS)_[A-Z0-9_]*)=.*/\1/p'); do unset \$n; done
export HOME=$W/home XDG_RUNTIME_DIR=$W/run SERVED=$W/served PATH=$bin:$W/tools:/usr/bin:/bin PHUX_SOCKET=$W/run/s PHUX_NO_SERVICE=1 SHELL=/bin/sh TMPDIR=$W/run
E
. $W/env.sh
cp $bin/phux $W/was.phux; cp $bin/phux-mcp $W/was.mcp
phux server >$W/server.log 2>&1 & pids="$pids $!"
for i in $(seq 40); do phux ls >/dev/null 2>&1 && break; sleep .1; done; phux new -d work >/dev/null 2>&1 || phux new --json -s work >/dev/null
open() { mkfifo $W/$1.in; phux-mcp <$W/$1.in >$W/$1.out 2>$W/$1.err & pids="$pids $!"; eval "$1=$!"; eval "exec $2>$W/$1.in"; }
ask() { # NAME FD ID TOOL [ARGS]
  echo '{"jsonrpc":"2.0","id":'$3',"method":"tools/call","params":{"name":"'$4'","arguments":'${5:-{\}}'}}' >&$2
  for i in $(seq 100); do grep -q "\"id\":$3[,}]" $W/$1.out && break; sleep .1; done
  grep "\"id\":$3[,}]" $W/$1.out | grep -q '"isError":false' || { grep "\"id\":$3[,}]" $W/$1.out | cut -c1-400; cat $W/$1.err; return 1; }
}
sizes() { wc -c <$bin/phux | tr -d "\n"; echo " + $(wc -c <$bin/phux-mcp)"; }
echo "installed: $(phux --version); $(sizes)"
open a 5; ok "old phux-mcp answers" ask a 5 1 phux_ls
echo "--- update"; phux update 2>&1 | sed 's/^/      /' || phux update
echo "installed: $(phux --version); $(sizes)"
ok "phux-mcp is the small file" cmp -s $bin/phux-mcp $repo/packaging/phux-mcp
ok "the old phux-mcp goes on: a call in it" ask a 5 2 phux_ls
ok "and one that runs phux" ask a 5 3 phux_status
ok "phux-mcp --version" bash -c 'phux-mcp --version | grep "^phux-mcp "'
phux-mcp nonsense 2>/dev/null; ok "a wrong argument ends with 2" test $? -eq 2
ok "phux mcp --schema is phux-mcp --schema" bash -c 'cmp <(phux mcp --schema) <(phux-mcp --schema)'
open b 6; ok "the new phux-mcp answers" ask b 6 1 phux_ls
echo "      it is $(ps -o command= -p $b)"
echo "--- rollback"; phux update --rollback 2>&1 | sed 's/^/      /'
echo "installed: $(phux --version); $(sizes)"
ok "both files are the old ones" bash -c "cmp $W/was.phux $bin/phux && cmp $W/was.mcp $bin/phux-mcp"
ok "the new phux-mcp goes on" ask b 6 2 phux_ls
ok "and one that runs phux" ask b 6 3 phux_status
ok "the first one too" ask a 5 4 phux_ls
open c 7; ok "the old phux-mcp starts and answers" ask c 7 1 phux_ls
ok "old phux mcp too" bash -c 'phux mcp --version | grep "^phux-mcp "'
echo "--- between the two renames: the new phux-mcp beside the old phux"
rm -f $bin/phux-mcp; cp $repo/packaging/phux-mcp $bin/phux-mcp
phux-mcp </dev/null; echo "      exit $?"; phux mcp </dev/null; echo "      exit $?"
rm -f $bin/phux-mcp; cp $W/was.mcp $bin/phux-mcp
echo "--- update again"; phux update 2>&1 | tail -3 | sed 's/^/      /'
ok "phux-mcp" bash -c 'phux-mcp --version | grep "^phux-mcp "'
ls -A $bin
