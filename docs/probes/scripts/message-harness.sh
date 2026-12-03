#!/bin/sh
# RPL-3: post one message to a real Claude Code session's inbox socket through Nakama's message
# module (crates/nakama-core/src/replies/message.rs), and check that it starts a turn. The line
# format is not in Anthropic's docs, so run this on each new Claude Code version (PRD 09 FR-8).
#
# Usage: message-harness.sh SOCKET [TRANSCRIPT]
#
#   SOCKET      the target session's inbox socket, /tmp/cc-socks/<pid>.sock, where <pid> is the
#               session's Claude Code process (the module checks that this process listens on it).
#               In the session, run `echo $CLAUDE_CODE_MESSAGING_SOCKET` (`!` in the CLI, or ask
#               Desktop to run it); Nakama also stores it as the session's `inbox_socket`.
#   TRANSCRIPT  optional: the session's transcript (.jsonl). With it, the script waits for the
#               message and the reply to show there; without it, watch the session yourself.
#
# Use an idle session made for the purpose, in a scratch folder: the message starts a real turn
# there, which costs a little usage. The message asks Claude to reply with a code in upper case;
# the code appears in lower case in the message, so finding it in upper case means Claude answered.
# Nothing is read from the transcript but those two strings, and nothing is printed from it.
#
# Exit status: 0 posted (and, with TRANSCRIPT, delivered and answered); 1 not posted or not seen.
set -eu

[ $# -ge 1 ] && [ $# -le 2 ] || { sed -n '2,19p' "$0"; exit 2; }
socket=$1 transcript=${2:-}
[ -z "$transcript" ] || [ -f "$transcript" ] || { echo "no transcript at $transcript" >&2; exit 2; }

# Which Claude Code owns the socket: the executable's path (Desktop's copy has the version in it)
# and, only when the process is `claude`, its --version. Process names only, never arguments.
pid=$(basename "$socket" .sock)
case "$pid" in
  '' | *[!0-9]*) echo "the socket is not named after a PID: not a Claude Code inbox socket" >&2; exit 2 ;;
esac
exe=$(ps -o comm= -p "$pid" 2>/dev/null || true)
if [ -z "$exe" ]; then
  echo "Claude Code: no process $pid (the session ended?)"
else
  echo "Claude Code process $pid: $exe"
  if [ "$(basename "$exe")" = claude ] && [ -x "$exe" ]; then
    echo "Claude Code version: $("$exe" --version 2>/dev/null || echo unknown)"
  fi
fi

code=nkh-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
upper=$(printf '%s' "$code" | tr '[:lower:]' '[:upper:]')
text="This is a test message from Nakama's message harness. Reply with only this code, in upper case, and do nothing else: $code"

repo=$(cd "$(dirname "$0")/../../.." && pwd)
cargo build --quiet --locked --manifest-path "$repo/Cargo.toml" -p nakama-core --example post-message
target=${CARGO_TARGET_DIR:-$repo/target}
posted_at=$(date +%s)
"$target/debug/examples/post-message" "$socket" "$pid" "$text"
echo "Posted code $code at $(date -r "$posted_at" '+%H:%M:%S')."

if [ -z "$transcript" ]; then
  echo "Check the session: it should start a turn and reply $upper."
  exit 0
fi

# Delivered: the code shows in the transcript. Answered: the upper-case code does too.
delivered= answered=
for _ in $(seq 1 120); do
  [ -n "$delivered" ] || ! grep -qF "$code" "$transcript" || delivered=$(($(date +%s) - posted_at))
  [ -n "$answered" ] || ! grep -qF "$upper" "$transcript" || answered=$(($(date +%s) - posted_at))
  [ -z "$delivered" ] || [ -z "$answered" ] || break
  sleep 1
done
if [ -n "$delivered" ]; then echo "Delivered: within ${delivered}s"; else echo "Delivered: not seen in 120s"; fi
if [ -n "$answered" ]; then echo "Answered: within ${answered}s"; else echo "Answered: not seen in 120s"; fi
[ -n "$delivered" ] && [ -n "$answered" ]
