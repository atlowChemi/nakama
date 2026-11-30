#!/bin/sh
# Runs the spike once with a fake HOME and fake Nakama dirs, waits for it to exit (60 s at most)
# and prints its log. Usage: run.sh <out-dir> <executable> [ENV=value ...]
# The executable is target/debug/menu-bar-spike or <bundle>.app/Contents/MacOS/menu-bar-spike.
set -eu
out=$1 exe=$2; shift 2
mkdir -p "$out/home/Library" "$out/shots"
(
  cd "$out"
  env HOME="$out/home" NAKAMA_DATA_DIR="$out/data" NAKAMA_SOCKET="$out/nakama.sock" \
    NAKAMA_INSTALLER_HOME="$out/home" SPIKE_SHOT_DIR="$out/shots" "$@" "$exe" >"$out/log.txt" 2>&1 &
  pid=$!
  i=0
  while kill -0 "$pid" 2>/dev/null && [ $i -lt "${SPIKE_WAIT:-60}" ]; do sleep 1; i=$((i + 1)); done
  kill "$pid" 2>/dev/null && echo "killed after ${i}s" || true
  wait "$pid" || echo "exit status $?"
)
grep -v '^[[:space:]]*$' "$out/log.txt"
