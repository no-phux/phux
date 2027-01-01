#!/bin/bash
# Says from a session of its own how this Mac is, so that a stopped group and a dead machine can be told apart.
say() { gh api "repos/$GITHUB_REPOSITORY/statuses/$GITHUB_SHA" -f state=pending -f context="$TRY $1" -f description="$(printf '%s' "$2" | tr '\n' ' ' | cut -c1-139)" >/dev/null 2>&1; }
# A file goes out as a blob of this repository, as no step is left to upload it.
out() {
  local sha
  sha="$(base64 <"$2" | tr -d '\n' | jq -Rs '{content: ., encoding: "base64"}' | gh api "repos/$GITHUB_REPOSITORY/git/blobs" --input - -q .sha 2>&1)"
  say "blob-$1" "$sha $(wc -c <"$2" | tr -d ' ')"
}
tell() {
  say ended "the scripts are gone, runner: $(pgrep -l Runner | tr '\n' ' ') WindowServer: $(ps -Ao etime,comm | grep WindowServer | head -1)"
  ps -Ao pid,ppid,pgid,stat,lstart,user,args >/tmp/ps-now; out ps-now /tmp/ps-now
  cp "$(ls -t "$RUNNER_TEMP"/proof/ps-* | sed -n 2p)" /tmp/ps-before; out ps-before /tmp/ps-before
  (sudo ls -lT /Library/Logs/DiagnosticReports ~/Library/Logs/DiagnosticReports) >/tmp/reports 2>&1; out reports /tmp/reports
  for one in $(sudo find /Library/Logs/DiagnosticReports "$HOME/Library/Logs/DiagnosticReports" -type f -mmin -4 \( -name '*.ips' -o -name '*.crash' -o -name '*.panic' -o -name '*.diag' \) 2>/dev/null | tr ' ' '?' | head -6); do
    # shellcheck disable=SC2086 # A name with a blank in it is matched again.
    sudo cat $one | head -c 400000 >/tmp/one; out "report-$(basename "$one" | cut -c1-40)" /tmp/one
  done
  sudo log show --last 3m --style compact --predicate 'process IN {"WindowServer","loginwindow","launchd","SecurityAgent","runningboardd","sessionlogoutd","watchdogd"}' 2>&1 | tail -c 6000000 | gzip >/tmp/log.gz; out log /tmp/log.gz
  sudo log show --last 3m --style compact --predicate 'eventMessage CONTAINS[c] "logout" OR eventMessage CONTAINS[c] "log out" OR eventMessage CONTAINS[c] "session ended" OR eventMessage CONTAINS "Termination"' 2>&1 | head -c 2000000 >/tmp/log2; out log2 /tmp/log2
  say told "$(date -u +%T)"
}
n=0
while sleep 1; do
  n=$((n + 1))
  ps -Ao pid,ppid,pgid,stat,etime,%cpu,rss,args >"$RUNNER_TEMP/proof/ps-$((n % 40))"
  now="$(find "$RUNNER_TEMP/proof/scripts" -mindepth 1 -maxdepth 1 -type d -print0 2>/dev/null | xargs -0 ls -dt 2>/dev/null | head -3 | xargs -n1 basename 2>/dev/null)"
  say run "$n/$(cat "$RUNNER_TEMP/proof/time") $(sysctl -n vm.loadavg) $(memory_pressure -Q | grep -o '[0-9]*%$') n=$(ps -A | wc -l | tr -d ' ') $now"
  top="$(ps -Ao %cpu,etime,comm -r | awk 'NR>1 && NR<7 {n=split($3,a,"/"); printf "%s:%s:%s ", $1, $2, substr(a[n],1,14)}')"
  say top "$n $top"
  pid="$(cat "$RUNNER_TEMP/proof/pid" 2>/dev/null)"
  if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null && ! pgrep Runner.Worker >/dev/null; then tell; exit; fi
  held="$(ps -Ao stat,pid,pgid,comm | awk '$1 ~ /^T/ {n=split($4,a,"/"); print $2 "/" $3 a[n]}')"
  [ -n "$held" ] && say held "$n $held"
  [ -s /tmp/holds ] && say hold "$n $(tail -n 3 /tmp/holds)"
done
