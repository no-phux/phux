#!/bin/bash
# Says from a session of its own how this Mac is, so that a stopped group and a dead machine can be told apart.
say() { gh api "repos/$GITHUB_REPOSITORY/statuses/$GITHUB_SHA" -f state=pending -f context="$TRY $1" -f description="$(printf '%s' "$2" | tr '\n' ' ' | cut -c1-139)" >/dev/null 2>&1; }
n=0
while sleep 5; do
  n=$((n + 1))
  ps -Ao pid,ppid,pgid,stat,etime,%cpu,rss,args >"$RUNNER_TEMP/proof/ps-$((n % 40))"
  now="$(find "$RUNNER_TEMP/proof/scripts" -mindepth 1 -maxdepth 1 -type d -print0 2>/dev/null | xargs -0 ls -dt 2>/dev/null | head -3 | xargs -n1 basename 2>/dev/null)"
  say run "$n $(sysctl -n vm.loadavg) $(memory_pressure -Q | grep -o '[0-9]*%$') n=$(ps -A | wc -l | tr -d ' ') $now"
  held="$(ps -Ao stat,pid,pgid,comm | awk '$1 ~ /^T/ {n=split($4,a,"/"); print $2 "/" $3 a[n]}')"
  [ -n "$held" ] && say held "$n $held"
  [ -s /tmp/holds ] && say hold "$n $(tail -n 3 /tmp/holds)"
done
