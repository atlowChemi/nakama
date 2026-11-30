#!/bin/sh
# Launches the bundle through Launch Services (`open`) with a fake HOME and records the process's
# ApplicationType (Foreground = Dock icon, UIElement = none) every few ms for 3 s, then quits it.
# Usage: launch-type.sh <out-dir> <bundle.app> [VAR=value ...]
set -eu
out=$1 app=$2; shift 2
mkdir -p "$out/home/Library"
envs="--env HOME=$out/home --env NAKAMA_DATA_DIR=$out/data --env NAKAMA_SOCKET=$out/nakama.sock --env NAKAMA_INSTALLER_HOME=$out/home"
for kv in "$@"; do envs="$envs --env $kv"; done
exe="$app/Contents/MacOS/menu-bar-spike"
# shellcheck disable=SC2086
open -n $envs --stderr "$out/log.txt" "$app"
start=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
pid=""
while :; do
  now=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
  t=$(echo "$now - $start" | bc)
  [ "$(echo "$t > 3" | bc)" = 1 ] && break
  [ -z "$pid" ] && pid=$(pgrep -f "^$exe" | head -1 || true)
  [ -n "$pid" ] && echo "$t $(lsappinfo info -only ApplicationType "$pid" 2>/dev/null)"
done | uniq -f1 -c
[ -n "$(pgrep -f "^$exe" || true)" ] && pkill -f "^$exe" && echo "quit spike"
