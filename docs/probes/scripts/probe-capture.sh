#!/bin/sh
# HKH-P1 (#21), HKH-P2 (#22), ING-P1 (#15): turn the debug helper's probe capture on or off.
#
# Usage: probe-capture.sh on [--helper PATH] [--no-watch]
#        probe-capture.sh off [--discard]
#        probe-capture.sh status
#
# The capture folder is $TMPDIR/nakama-probe/. A DEBUG build of the helper (target/debug/nakama,
# which `pnpm dev` builds) writes one JSON file there per hook run while the folder exists; a
# release build never does. Each file holds the raw hook payload, timings, the process chain and
# the names (not values) of CLAUDE* variables, except an allowlist of non-secret ones. The files
# are private work data: keep them out of the repository and out of issues and pull requests.
#
#   on       Creates the folder (mode 0700), checks the helper captures by running it once with an
#            empty payload (it sends nothing) and removing that test file, and starts the liveness
#            watcher (probe-liveness-watch.py) in the background unless --no-watch is given.
#            --helper defaults to this checkout's target/debug/nakama, the helper `pnpm dev`
#            installs hooks for.
#   off      Stops the watcher, then renames the folder to $TMPDIR/nakama-probe-done-<time>/ so
#            the captures stay for analysis and capture stops. --discard deletes them instead.
#   status   Says whether capture is on, and how many captures the folder holds.
#
# Run it from a terminal app (Terminal, iTerm), not from inside a Claude session: quitting Claude
# Desktop is one of the probe scenarios, and must not stop the watcher.
set -eu
# Everything this script creates (the folder, the watcher's log and PID file) is private.
umask 077

usage() { sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
[ $# -ge 1 ] || usage
command=$1
shift

[ -n "${TMPDIR:-}" ] || { echo "TMPDIR is not set; the helper captures only into \$TMPDIR/nakama-probe" >&2; exit 2; }
tmp=${TMPDIR%/}
dir=$tmp/nakama-probe
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
watch_pid=$dir/.watcher.pid

# GUI apps such as Claude Desktop get $TMPDIR from launchd: the per-user temporary folder. If this
# shell's differs, Desktop's hooks would look for the capture folder somewhere else.
user_tmp=$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || true)
if [ -n "$user_tmp" ] && [ "${user_tmp%/}" != "$tmp" ]; then
  echo "warning: TMPDIR ($tmp) is not the per-user temporary folder (${user_tmp%/}) that Claude Desktop's hooks see" >&2
fi

count_captures() { find "$1" -maxdepth 1 -name '*.json' -type f | wc -l | tr -d ' '; }

stop_watcher() {
  [ -f "$watch_pid" ] || return 0
  pid=$(cat "$watch_pid")
  # Only stop the process this script started: the pid must still run the watcher script.
  if ps -o command= -p "$pid" 2>/dev/null | grep -q 'probe-liveness-watch.py'; then
    kill "$pid" && echo "stopped the liveness watcher (pid $pid)"
  else
    echo "the liveness watcher (pid $pid) was no longer running"
  fi
  rm -f "$watch_pid"
}

case $command in
on)
  helper=$root/target/debug/nakama watch=1
  while [ $# -gt 0 ]; do
    case $1 in
    --helper) [ $# -ge 2 ] || usage; helper=$2; shift 2 ;;
    --no-watch) watch=0; shift ;;
    *) usage ;;
    esac
  done
  if [ -L "$dir" ] || { [ -e "$dir" ] && [ ! -d "$dir" ]; }; then
    echo "refusing: $dir exists and is not a directory" >&2; exit 1
  fi
  if [ -d "$dir" ]; then
    chmod 700 "$dir"
    echo "capture folder already existed: $dir ($(count_captures "$dir") captures); set its mode to 0700"
  else
    (umask 077 && mkdir "$dir")
    echo "created capture folder $dir (mode 0700): capture is ON for debug helpers"
  fi

  # Self-test: an empty payload has no session, so the helper sends nothing; in a debug build the
  # socket override also points it away from the real one.
  if [ -x "$helper" ]; then
    printf '{}' | NAKAMA_SOCKET="$dir/.self-test.sock" "$helper" hook NakamaProbeSelfTest >/dev/null 2>&1 || true
    test_files=$(find "$dir" -maxdepth 1 -name '*-NakamaProbeSelfTest.json' -type f)
    if [ -n "$test_files" ]; then
      echo "$test_files" | while IFS= read -r file; do rm -f "$file"; done
      echo "self-test: $helper captures (test capture written and removed)"
    else
      echo "warning: $helper wrote no capture. It is a release build or predates the capture; rebuild it (pnpm dev) and re-run 'on'" >&2
    fi
  else
    echo "warning: no helper at $helper; pass --helper with the helper your hooks run" >&2
  fi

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
    n=$(count_captures "$dir")
    rm -rf "$dir"
    echo "deleted $dir and its $n captures: capture is OFF"
  else
    done_dir=$tmp/nakama-probe-done-$(date +%Y%m%d-%H%M%S)
    mv "$dir" "$done_dir"
    echo "moved $dir to $done_dir ($(count_captures "$done_dir") captures): capture is OFF"
    echo "summarise with: python3 $here/probe-summary.py $done_dir"
  fi
  ;;
status)
  if [ -d "$dir" ]; then
    echo "capture is ON: $dir ($(count_captures "$dir") captures)"
    if [ -f "$watch_pid" ] && ps -o command= -p "$(cat "$watch_pid")" 2>/dev/null | grep -q 'probe-liveness-watch.py'; then
      echo "liveness watcher running (pid $(cat "$watch_pid"))"
    else
      echo "liveness watcher not running"
    fi
  else
    echo "capture is OFF: $dir does not exist"
  fi
  for old in "$tmp"/nakama-probe-done-*; do
    [ -d "$old" ] && echo "finished capture: $old ($(count_captures "$old") captures)"
  done
  ;;
*) usage ;;
esac
