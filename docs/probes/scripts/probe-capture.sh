#!/bin/sh
# HKH-P1 (#21), HKH-P2 (#22), ING-P1 (#15): turn the debug helper's probe capture on or off.
#
# Usage: probe-capture.sh on [--helper PATH] [--no-watch]
#        probe-capture.sh off [--discard]
#        probe-capture.sh status [--helper PATH]
#
# The capture folder is $TMPDIR/nakama-probe/. A DEBUG build of the helper (target/debug/nakama,
# which `pnpm dev` builds) writes a record and the raw payload there for each hook run while the
# folder exists; a release build never does. A record holds timings, the process chain and the
# names (not values) of CLAUDE* variables, except an allowlist of non-secret ones. The files are
# private work data: keep them out of the repository and out of issues and pull requests.
#
#   on       Creates the folder (mode 0700), runs the self-test below, and starts the liveness
#            watcher (probe-liveness-watch.py) in the background unless --no-watch is given.
#   off      Stops the watcher, then renames the folder to $TMPDIR/nakama-probe-done-<time>/ so
#            the captures stay for analysis and capture stops. --discard deletes them instead.
#   status   Says whether capture is on and how many records the folder holds, and runs the
#            self-test, which catches a helper rebuilt without the capture.
#
# Self-test: runs the helper once with an empty payload (it has no session, so nothing is sent),
# checks it wrote a record, and removes that record. By default the helper is the one the hooks
# really run: the `helper=` line of Nakama's guard script, ~/.nakama/bin/nakama-hook, which
# Connect points at the `nakama` next to the app it was made from (target/debug/nakama for
# `pnpm dev`). --helper tests another one instead. Anything that rebuilds that helper from a
# branch without the capture (`cargo test`, `pnpm verify`, `pnpm dev` on another branch) turns
# capture off without a word, so run `status` now and then while capturing.
#
# Run it from a terminal app (Terminal, iTerm), not from inside a Claude session: quitting Claude
# Desktop is one of the probe scenarios, and must not stop the watcher.
set -eu
# Everything this script creates (the folder, the watcher's log and PID file) is private.
umask 077

usage() { sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
[ $# -ge 1 ] || usage
command=$1
shift

[ -n "${TMPDIR:-}" ] || { echo "TMPDIR is not set; the helper captures only into \$TMPDIR/nakama-probe" >&2; exit 2; }
tmp=${TMPDIR%/}
dir=$tmp/nakama-probe
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
watch_pid=$dir/.watcher.pid
guard=$HOME/.nakama/bin/nakama-hook
helper=
self_test_hook=NakamaProbeSelfTest

# GUI apps such as Claude Desktop get $TMPDIR from launchd: the per-user temporary folder. If this
# shell's differs, Desktop's hooks would look for the capture folder somewhere else.
user_tmp=$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || true)
if [ -n "$user_tmp" ] && [ "${user_tmp%/}" != "$tmp" ]; then
  echo "warning: TMPDIR ($tmp) is not the per-user temporary folder (${user_tmp%/}) that Claude Desktop's hooks see" >&2
fi

count_records() { find "$1" -maxdepth 1 -name '*.json' -type f | wc -l | tr -d ' '; }

watcher_running() {
  [ -f "$watch_pid" ] && ps -o command= -p "$(cat "$watch_pid")" 2>/dev/null | grep -q 'probe-liveness-watch.py'
}

stop_watcher() {
  [ -f "$watch_pid" ] || return 0
  pid=$(cat "$watch_pid")
  # Only stop the process this script started: the pid must still run the watcher script.
  if watcher_running; then
    kill "$pid" && echo "stopped the liveness watcher (pid $pid)"
  else
    echo "the liveness watcher (pid $pid) was no longer running"
  fi
  rm -f "$watch_pid"
}

# The helper the guard script runs: its `helper='...'` line, single-quoted as Nakama writes it
# (a quote inside is written '\''). Prints nothing if there is no such line.
guard_helper() {
  [ -f "$guard" ] || return 0
  line=$(sed -n "s/^helper=//p" "$guard" | head -n 1)
  case $line in
  "'"*"'") ;;
  *) return 0 ;;
  esac
  line=${line#\'}
  line=${line%\'}
  printf '%s\n' "$line" | sed "s/'\\\\''/'/g"
}

# Runs the helper once into the capture folder and reports whether it captured. Returns 1 if not.
self_test() {
  if [ -z "$helper" ]; then
    helper=$(guard_helper)
    if [ -z "$helper" ]; then
      echo "WARNING: no helper found in $guard: Nakama is not connected, so no hook runs the helper. Connect from the pnpm dev app (or pass --helper to test one)" >&2
      return 1
    fi
    echo "the hooks run $helper (from $guard)"
    case $helper in
    "$root"/target/debug/nakama) ;;
    *) echo "note: that is not this checkout's target/debug/nakama ($root)" >&2 ;;
    esac
  fi
  case $helper in
  */Contents/MacOS/nakama) echo "WARNING: $helper is a packaged app's helper, a release build: it never captures. Connect from the pnpm dev app of the checkout you rebuilt" >&2 ;;
  esac
  if [ ! -x "$helper" ]; then
    echo "warning: no helper at $helper; pass --helper with the helper your hooks run" >&2
    return 1
  fi
  # In a debug build the socket override also points it away from the real socket.
  printf '{}' | NAKAMA_SOCKET="$dir/.self-test.sock" "$helper" hook "$self_test_hook" >/dev/null 2>&1 || true
  found=$(find "$dir" -maxdepth 1 -name "*-$self_test_hook.json" -type f)
  find "$dir" -maxdepth 1 -name "*-$self_test_hook.*" -type f -exec rm -f {} +
  if [ -n "$found" ]; then
    echo "self-test: $helper captures (test record written and removed)"
  else
    echo "WARNING: $helper wrote no record: it is a release build or was built without the capture. Nothing is being captured. Rebuild it from a checkout with the capture (pnpm dev), or Connect from the pnpm dev app of such a checkout, and run status again" >&2
    return 1
  fi
}

parse_helper() {
  while [ $# -gt 0 ]; do
    case $1 in
    --helper) [ $# -ge 2 ] || usage; helper=$2; shift 2 ;;
    --no-watch) [ "$command" = on ] || usage; watch=0; shift ;;
    *) usage ;;
    esac
  done
}

case $command in
on)
  watch=1
  parse_helper "$@"
  if [ -L "$dir" ] || { [ -e "$dir" ] && [ ! -d "$dir" ]; }; then
    echo "refusing: $dir exists and is not a directory" >&2; exit 1
  fi
  if [ -d "$dir" ]; then
    chmod 700 "$dir"
    echo "capture folder already existed: $dir ($(count_records "$dir") records); set its mode to 0700"
  else
    mkdir "$dir"
    echo "created capture folder $dir (mode 0700): capture is ON for debug helpers"
  fi
  self_test || true
  if [ "$watch" = 1 ]; then
    stop_watcher
    nohup python3 "$here/probe-liveness-watch.py" "$dir" >"$dir/.watcher.log" 2>&1 &
    echo $! >"$watch_pid"
    echo "started the liveness watcher (pid $!), logging process exits to $dir/liveness.jsonl"
  fi
  ;;
off)
  discard=0
  while [ $# -gt 0 ]; do
    case $1 in
    --discard) discard=1; shift ;;
    *) usage ;;
    esac
  done
  [ -d "$dir" ] || { echo "capture is already OFF: $dir does not exist"; exit 0; }
  stop_watcher
  if [ "$discard" = 1 ]; then
    n=$(count_records "$dir")
    rm -rf "$dir"
    echo "deleted $dir and its $n records: capture is OFF"
  else
    done_dir=$tmp/nakama-probe-done-$(date +%Y%m%d-%H%M%S)
    mv "$dir" "$done_dir"
    echo "moved $dir to $done_dir ($(count_records "$done_dir") records): capture is OFF"
    echo "summarise with: python3 '$here/probe-summary.py' '$done_dir'"
  fi
  ;;
status)
  parse_helper "$@"
  status=0
  if [ -d "$dir" ]; then
    echo "capture is ON: $dir ($(count_records "$dir") records)"
    if watcher_running; then
      echo "liveness watcher running (pid $(cat "$watch_pid"))"
    else
      echo "liveness watcher not running"
    fi
    self_test || status=1
  else
    echo "capture is OFF: $dir does not exist"
  fi
  for old in "$tmp"/nakama-probe-done-*; do
    [ -d "$old" ] && echo "finished capture: $old ($(count_records "$old") records)"
  done
  exit "$status"
  ;;
*) usage ;;
esac
