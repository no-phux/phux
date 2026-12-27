set -u
T=$RUNNER_TEMP
get() { mkdir -p $T/dl-$2 $T/$2; gh run download $1 -n cli-x86_64-unknown-linux-gnu -D $T/dl-$2; tar -xzf $T/dl-$2/phux-*.tar.gz -C $T/$2 --strip-components=1; }
get 52108764054 c87583625
mkdir -p $T/v1; cp "$(bun tools/main.ts old-phux)" $T/v1/phux
sudo apt-get install -y -q bpftrace > $T/apt.log 2>&1 || tail -5 $T/apt.log
cd .github/try
cp -r $T/v1 $T/v1b
for r in 1 2 3; do for n in v1 c87583625; do timeout 200 bun stage.ts $T/$n/phux $T/v1/phux $T/c87583625/phux $T/v1b/phux; done; done
