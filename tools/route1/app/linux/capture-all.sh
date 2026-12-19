#!/bin/bash
# Captures the refs/ set from the original app on Linux (setup.sh first) into <out> in the refs/ layout:
#   capture-all.sh <out> [theme size "state ..."]
# Each group of states gets a freshly started app (run.sh), because the mock keeps turns and open panels.
# Without arguments it takes every reference refs/ holds for the 26.1120 app.
set -u
OUT=$(realpath -m "${1:?usage: capture-all.sh <out> [theme size \"state ...\"]}")
shift
R=${R:-/tmp/cgx-route1-linux}
PORT=${PORT:-29601}
# Provenance written into each spec.json: the version of the bundle setup.sh extracted.
R1_APP_VERSION=$(jq -r .version "$R/asar/package.json" 2>/dev/null || true)
export R1_APP_VERSION
here=$(cd "$(dirname "$0")" && pwd)
MAIN="home sidebar composer settings mobile automations screenshot"
jobs=()
if [ $# -eq 3 ]; then
  jobs=("$1 $2 $3")
else
  for theme in dark light; do
    for size in 1280x832 1440x900; do
      jobs+=("$theme $size $MAIN" "$theme $size thread" "$theme $size diff" "$theme $size terminal")
    done
    jobs+=("$theme 1280x832 profile-menu")
  done
  jobs+=("dark 1280x832 chat-options chat-options-organize chat-options-sort")
  for s in files-markdown files-open files-tabs files-find thread-approval thread-worked thread-tools thread-code \
    composer-rest composer-typed mode-menu diff-menu mobile-continuation plugins skills; do
    jobs+=("dark 1280x832 $s")
  done
fi
mkdir -p "$OUT"
fail=0
for job in "${jobs[@]}"; do
  read -r theme size states <<<"$job"
  R="$R" PORT="$PORT" R1_SIZE="$size" "$here/run.sh" "$theme" >/dev/null
  for _ in $(seq 60); do
    curl -s "http://127.0.0.1:$PORT/json" | grep -q 'app://' && break
    sleep 2
  done
  sleep 20
  for s in $states; do
    if r=$(cd "$OUT" && R1_INJECT="$R/app/inject.jsonl" R1_APP_CDP="http://127.0.0.1:$PORT" R1_OUT="$OUT" \
      timeout 240 node "$here/../../capture.mjs" "$s" "$theme" "${size%x*}" "${size#*x}" 2>&1); then
      echo "ok   $theme $size $s"
    else
      echo "FAIL $theme $size $s: $(grep -m1 '^Error' <<<"$r" | cut -c1-300)"
      fail=1
    fi
  done
done
R="$R" PORT="$PORT" "$here/stop.sh"
exit $fail
