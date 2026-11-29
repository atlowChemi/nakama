#!/bin/sh
# INS-P1: run a real Claude Code once against COPIES of its config with Nakama's entries added, and
# record (1) which process is the helper's parent for each hook form, (2) whether Claude rewrites
# either file, and (3) whether a concurrent edit to .claude.json survives Claude's own writes.
#
# Usage: claude-isolated-run.sh SETTINGS_COPY CLAUDE_JSON_COPY WORKDIR
#
#   SETTINGS_COPY     a copy of ~/.claude/settings.json (never the real file)
#   CLAUDE_JSON_COPY  a copy of ~/.claude.json (never the real file)
#   WORKDIR           an empty scratch directory; everything is written there
#
# Claude Code is pointed at WORKDIR/config with CLAUDE_CONFIG_DIR, which moves both files
# ($CLAUDE_CONFIG_DIR/settings.json and $CLAUDE_CONFIG_DIR/.claude.json). It sends one trivial
# prompt to Haiku. The user's own MCP servers are dropped from the copy so they are not started.
# Logs record process names and PIDs, never payloads.
#
# Optional environment:
#   SHELL_ASYNC_EVENT / EXEC_ASYNC_EVENT   which hook gets which form (defaults SessionStart / Stop)
#   CLAUDE_CODE_OAUTH_TOKEN                passed through (never logged) for a logged-in run; without
#                                          it the isolated config has no login, no prompt is sent,
#                                          and only the hooks before the model call fire
set -eu
shell_async=${SHELL_ASYNC_EVENT:-SessionStart} exec_async=${EXEC_ASYNC_EVENT:-Stop}

[ $# -eq 3 ] || { sed -n '2,16p' "$0"; exit 2; }
settings_src=$1 claude_json_src=$2 work=$3
[ -d "$work" ] && [ -z "$(ls -A "$work")" ] || { echo "WORKDIR must be an existing empty directory" >&2; exit 2; }
# Compare resolved paths, so a symlink or a ./ path cannot reach the real files.
real_dir=$(realpath "$HOME/.claude" 2>/dev/null || echo "$HOME/.claude")
real_json=$(realpath "$HOME/.claude.json" 2>/dev/null || echo "$HOME/.claude.json")
for path in "$settings_src" "$claude_json_src" "$work"; do
  resolved=$(realpath "$path") || { echo "cannot resolve $path" >&2; exit 2; }
  case "$resolved/" in
    "$real_dir/"*) echo "refusing: $path is inside the real ~/.claude" >&2; exit 2 ;;
  esac
  [ "$resolved" != "$real_json" ] || { echo "refusing: $path is the real ~/.claude.json" >&2; exit 2; }
done

here=$(cd "$(dirname "$0")" && pwd)
probe="$here/json-edit-probe/target/release/json-edit-probe"
[ -x "$probe" ] || (cd "$here/json-edit-probe" && cargo build --release --quiet)
work=$(cd "$work" && pwd)
iso="$work/config" home="$work/fakehome" log="$work/hooks.log"
mkdir -p "$iso" "$home/.nakama/bin" "$home/Nakama.app/Contents/MacOS" "$work/cwd"

# The guard script as designed in Q9: exit 0 quietly if the app is gone, else exec the helper.
helper="$home/Nakama.app/Contents/MacOS/nakama"
cat > "$home/.nakama/bin/nakama-hook" <<EOF
#!/bin/sh
[ -x '$helper' ] || exit 0
exec '$helper' hook "\$@"
EOF
# A status line forwarder stand-in: logs, then runs the original command.
cat > "$home/.nakama/bin/nakama-statusline" <<EOF
#!/bin/sh
echo "statusline self=\$\$ ppid=\$PPID" >> '$log'
input=\$(cat); [ \$# -eq 0 ] || printf '%s' "\$input" | sh -c "\$1"
EOF
# The helper stub: logs its parent chain (names and PIDs only) and, at SessionStart, edits the
# isolated .claude.json the way a concurrent Connect would.
cat > "$helper" <<EOF
#!/bin/sh
[ "\$1" = hook ] || exit 0
name=\$2
[ "\$name" = PermissionRequest ] && printf '{}'
event=\$(/usr/bin/python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("hook_event_name","?"))' 2>/dev/null || echo unreadable)
chain= pid=\$\$
for _ in 1 2 3 4 5 6; do
  line=\$(ps -o ppid=,comm= -p "\$pid" 2>/dev/null) || break
  ppid=\$(echo "\$line" | awk '{print \$1}'); comm=\$(echo "\$line" | awk '{\$1=""; print substr(\$0,2)}')
  chain="\$chain \$(basename "\$comm")[\$pid]"
  [ "\$ppid" -gt 1 ] || break; pid=\$ppid
done
echo "\$name event=\$event self=\$\$ ppid=\$PPID chain=\$chain" >> '$log'
if [ "\$name" = SessionStart ]; then
  /usr/bin/python3 -I - '$iso/.claude.json' <<'PY'
import os, sys
p = sys.argv[1]
t = open(p).read()
t = t.replace("{\n", '{\n  "nakamaProbeSentinel": true,\n', 1)
open(p + ".tmp", "w").write(t)
os.replace(p + ".tmp", p)
PY
  echo "sentinel written" >> '$log'
fi
exit 0
EOF
chmod 755 "$home/.nakama/bin/nakama-hook" "$home/.nakama/bin/nakama-statusline" "$helper"

# Copies: drop the user's MCP servers (stringify form is kept), then add Nakama's entries.
/usr/bin/python3 -I - "$claude_json_src" "$work/claude.base.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
d["mcpServers"] = {}
open(sys.argv[2], "w").write(json.dumps(d, indent=2, ensure_ascii=False))
PY
cp "$settings_src" "$work/settings.base.json"
# Four hooks that fire in a one-turn print run, one per form: shell or exec, async or not.
"$probe" add --kind settings --home "$home" --events "$shell_async" "$work/settings.base.json" "$work/s1.json" "$work/r1.json"
"$probe" add --kind settings --home "$home" --sync --events UserPromptSubmit "$work/s1.json" "$work/s2.json" "$work/r2.json"
"$probe" add --kind settings --home "$home" --exec-form --events "$exec_async" "$work/s2.json" "$work/s3.json" "$work/r3.json"
"$probe" add --kind settings --home "$home" --exec-form --sync --events SessionEnd "$work/s3.json" "$work/s4.json" "$work/r4.json"
# Every other hook in the plan, to see whether this version accepts them all.
"$probe" add --kind settings --home "$home" \
  --events PreToolUse,PostToolUse,PostToolUseFailure,PermissionRequest,Notification,StopFailure,Elicitation,ElicitationResult,PostToolBatch,PostCompact,SubagentStart,SubagentStop \
  "$work/s4.json" "$iso/settings.json" "$work/r5.json"
"$probe" add --kind global --home "$home" "$work/claude.base.json" "$iso/.claude.json" "$work/rg.json"
cp "$iso/settings.json" "$work/settings.before-run.json"
cp "$iso/.claude.json" "$work/claude.before-run.json"

# DRY_RUN=1 stops here, before Claude Code runs.
[ -z "${DRY_RUN:-}" ] || { echo "dry run: copies prepared in $work"; exit 0; }

cd "$work/cwd"
# HOME is the fake home, so neither Claude Code nor its hook shells can reach the real one (or read
# the real ~/.zshenv); CLAUDE_CONFIG_DIR is not the only safeguard. PATH still finds the real
# `claude` through its absolute install directory.
env -i HOME="$home" USER="$USER" SHELL="${SHELL:-/bin/zsh}" TERM=dumb \
  PATH="/usr/bin:/bin:/usr/sbin:/sbin:$HOME/.local/bin" \
  ${CLAUDE_CODE_OAUTH_TOKEN:+CLAUDE_CODE_OAUTH_TOKEN="$CLAUDE_CODE_OAUTH_TOKEN"} \
  CLAUDE_CONFIG_DIR="$iso" DISABLE_AUTOUPDATER=1 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 \
  /usr/bin/perl -e 'alarm shift; exec @ARGV' 180 \
  claude -p "Reply with the single word ok." --model haiku --debug-file "$work/debug.log" \
  > "$work/claude.out" 2> "$work/claude.err" &
claude_pid=$!
echo "claude pid=$claude_pid" >> "$log"
wait "$claude_pid" && echo "claude exit=0" >> "$log" || echo "claude exit=$?" >> "$log"
# Give async hooks up to 5 s to finish logging.
/usr/bin/perl -e 'for (1..50) { last if `grep -c event=SessionEnd $ARGV[0] 2>/dev/null` > 0; select(undef,undef,undef,0.1) }' "$log"

echo "done: see $log and $work"
