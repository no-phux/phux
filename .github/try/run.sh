set -u
T=$RUNNER_TEMP
get() { mkdir -p $T/dl-$2 $T/$2; gh run download $1 -n cli-x86_64-unknown-linux-gnu -D $T/dl-$2; tar -xzf $T/dl-$2/phux-*.tar.gz -C $T/$2 --strip-components=1; }
get 52099044669 dfc7b7c94; get 52108764054 c87583625; get 52111464698 typedfirst
mkdir -p $T/v1 $T/v1b; old=$(bun tools/main.ts old-phux); cp "$old" $T/v1/phux; cp "$old" $T/v1b/phux
lscpu | grep -i 'cpu(s)\|thread\|L3\|MHz'
cd .github/try
for r in 1 2 3; do echo "== all four at once"; bun cpu.ts 100 $T/v1/phux $T/dfc7b7c94/phux $T/c87583625/phux $T/typedfirst/phux | grep " p10 \|cpu"; done
for n in dfc7b7c94 c87583625 typedfirst; do echo "== the gate, $n"; bun cpu.ts 100 $T/v1/phux $T/v1b/phux $T/$n/phux; done
echo "== alone"; bun solo.ts 150 $T/v1/phux $T/dfc7b7c94/phux $T/c87583625/phux
sudo apt-get install -y -q bpftrace linux-tools-common linux-tools-$(uname -r) > $T/apt.log 2>&1 || tail -5 $T/apt.log
for n in v1 c87583625; do echo "== the way, $n"; bun way.ts $T/$n/phux $T/v1/phux $T/v1b/phux $T/c87583625/phux; head -3 $T/$n.err; done
for n in v1 c87583625; do
  bun solo.ts 150 $T/$n/phux & s=$!; sleep 9
  for p in $(pgrep -f "^$T/$n/phux .*server"); do sudo perf record -q -F 1999 -g -p $p -o $T/$n.perf -- sleep 5 > /dev/null 2>&1; echo "== profile $n"; sudo perf report -i $T/$n.perf --no-children -g none --stdio 2>/dev/null | grep -v '^#' | grep . | head -25; done; wait $s
done
