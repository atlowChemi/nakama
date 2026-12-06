#!/usr/bin/python3 -I
"""M3 probes (CNV-P1 #50, RPL-P1 #57, RPL-P2 #58, RPL-P3 #59): the probe kit.

Steps: docs/probes/M3-probe-steps.md. Standard library only, Python 3.9 (macOS's /usr/bin/python3).

Everything lives in one throwaway folder, ~/nakama-m3-probe (M3_PROBE_ROOT overrides it):

    bin/m3probe.py      a copy of this file: the hook command runs it
    config/             CLAUDE_CONFIG_DIR for terminal sessions, with the probe's hooks
    play-cli/           the folder terminal sessions run in
    play-desktop/       the folder Desktop sessions run in; its .claude/settings.json holds the
                        probe's hooks (only with `setup --desktop`)
    capture/            records, payloads, the live log, notes, messages sent, transcripts

It never writes to ~/.claude, ~/.claude.json or ~/.nakama. Terminal sessions are isolated with
CLAUDE_CONFIG_DIR. Desktop sessions cannot be (see the steps), so Claude Code itself writes their
transcripts under ~/.claude/projects as for any session; `cleanup` offers to delete those.

Commands (run from a terminal app, not inside a Claude session):

    setup [--desktop]           create the folders and hooks
    cli [--bypass]              start an isolated terminal Claude Code in play-cli
    watch                       follow the live log
    hold SECONDS ANSWER [--tool NAME]
                                arm the next permission request for NAME (default Bash): hold it
                                SECONDS, then answer allow, deny, deny-interrupt, empty (print
                                nothing) or object (print {}); one request only. For
                                --tool AskUserQuestion, question:LABEL allows with updatedInput =
                                the question plus answers, and question-raw:LABEL with the answers
                                alone (rows Q-6 to Q-9)
    disarm                      cancel an armed hold
    sessions                    list the sessions the hooks have seen
    send TARGET TEXT            post TEXT to a session's inbox socket as an ordinary peer (no
                                token); TARGET is cli, desktop or a session id prefix
    note STEP TEXT              add a timestamped observation
    status                      what is set up, armed and captured
    collect                     copy the sessions' transcripts into capture/transcripts
    cleanup                     remove the hooks, the isolated config and its login, keep capture/
    purge                       delete the whole folder, capture included (after the analysis)
    hook EVENT                  (the hook command itself; reads the payload on stdin)

The capture is private work data: whole prompts, tool input and output. Keep it out of the
repository; only sanitized fixtures are committed.
"""

import datetime
import hashlib
import json
import os
import re
import shlex
import shutil
import signal
import socket
import stat
import subprocess
import sys
import time

HOOK_EVENTS = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Stop",
    "StopFailure",
    "SubagentStart",
    "SubagentStop",
    "PreCompact",
    "PostCompact",
    "SessionEnd",
]
# A hold must end well inside the hook's timeout, or Claude Code cancels it.
PERMISSION_TIMEOUT = 180
OTHER_TIMEOUT = 15
MAX_HOLD = 150
# An armed hold no request took within this long is dropped, so one left behind at a pause never
# catches a request in a later sitting.
ARM_TTL = 600
# Held cross-session messages expire after this in the isolated config (the default is 5 min).
DIALOG_EXPIRY = "60s"
# Sessions start in this mode; without it Claude Code 2.1.332 started both in auto mode.
PERMISSIONS = {"defaultMode": "default"}

# Non-secret variables whose values are recorded. Every other CLAUDE* variable is recorded by name
# only; CLAUDE_CODE_MESSAGING_TOKEN and any OAuth token never by value.
ENV_VALUES = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_SESSION_NAME",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_PID",
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_AGENT_SDK_VERSION",
    "CLAUDE_CONFIG_DIR",
]

DENY_MESSAGE = "The M3 probe hook denied this call."
ANSWERS = {
    "allow": {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}},
    "deny": {
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {"behavior": "deny", "message": DENY_MESSAGE},
        }
    },
    "deny-interrupt": {
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {"behavior": "deny", "message": DENY_MESSAGE, "interrupt": True},
        }
    },
    "empty": None,
    "object": {},
}
# Answers built from the request: allow `AskUserQuestion` with `updatedInput` holding the answer
# (spec question Q84). LABEL answers every question in the request.
QUESTION_ANSWERS = ("question:", "question-raw:")


def valid_answer(answer):
    if answer in ANSWERS:
        return True
    return any(answer.startswith(k) and len(answer) > len(k) for k in QUESTION_ANSWERS)


def answer_body(answer, payload):
    """The output for an armed answer; None prints nothing."""
    if answer in ANSWERS:
        return ANSWERS[answer]
    kind, _, label = answer.partition(":")
    tool_input = payload.get("tool_input") if isinstance(payload.get("tool_input"), dict) else {}
    questions = tool_input.get("questions") if isinstance(tool_input.get("questions"), list) else []
    answers = {q["question"]: label for q in questions if isinstance(q, dict) and isinstance(q.get("question"), str)}
    if kind == "question":
        updated = dict(tool_input)
        updated["answers"] = answers
    else:  # question-raw: the answers alone, to learn whether a partial input is refused
        updated = {"answers": answers}
    return {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow", "updatedInput": updated}}}


# ----------------------------------------------------------------------------------------------
# Paths


def default_root():
    return os.path.realpath(os.path.expanduser(os.environ.get("M3_PROBE_ROOT", "~/nakama-m3-probe")))


def hook_root():
    # The hook runs bin/m3probe.py inside the root.
    return os.path.dirname(os.path.dirname(os.path.realpath(__file__)))


class Paths:
    def __init__(self, root):
        self.root = root
        self.bin = os.path.join(root, "bin")
        self.script = os.path.join(self.bin, "m3probe.py")
        self.config = os.path.join(root, "config")
        self.play_cli = os.path.join(root, "play-cli")
        self.play_desktop = os.path.join(root, "play-desktop")
        self.desktop_settings = os.path.join(self.play_desktop, ".claude", "settings.json")
        self.capture = os.path.join(root, "capture")
        self.records = os.path.join(self.capture, "records")
        self.control = os.path.join(self.capture, "control.json")
        self.log = os.path.join(self.capture, "events.log")
        self.sent = os.path.join(self.capture, "sent.jsonl")
        self.notes = os.path.join(self.capture, "notes.jsonl")
        self.setup_info = os.path.join(self.capture, "setup.json")
        self.transcripts = os.path.join(self.capture, "transcripts")
        self.closed = os.path.join(self.capture, ".closed")


REAL_CLAUDE_DIR = os.path.realpath(os.path.expanduser("~/.claude"))
REAL_CLAUDE_JSON = os.path.realpath(os.path.expanduser("~/.claude.json"))
REAL_NAKAMA_DIR = os.path.realpath(os.path.expanduser("~/.nakama"))


def check_root(root):
    # Only ever a throwaway folder named for the kit, never / or a real folder.
    if not os.path.basename(root).startswith("nakama-m3-probe") or os.path.dirname(root) in ("", os.sep):
        die("refusing: %s is not a throwaway folder named nakama-m3-probe…" % root)
    for real in (REAL_CLAUDE_DIR, REAL_NAKAMA_DIR):
        if root == real or root.startswith(real + os.sep) or real.startswith(root + os.sep):
            die("refusing: %s overlaps %s" % (root, real))
    if root == REAL_CLAUDE_JSON or root == os.path.realpath(os.path.expanduser("~")):
        die("refusing: %s is not a throwaway folder" % root)


def die(message, code=2):
    print(message, file=sys.stderr)
    sys.exit(code)


def now():
    return time.time()


def clock(t):
    # With the date: a sitting may span days.
    return datetime.datetime.fromtimestamp(t).strftime("%m-%d %H:%M:%S.%f")[:-3]


def write_private(path, data, exclusive=False):
    flags = os.O_WRONLY | os.O_CREAT | (os.O_EXCL if exclusive else os.O_TRUNC)
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(data)


def write_json_atomic(path, value):
    tmp = "%s.%d.tmp" % (path, os.getpid())
    write_private(tmp, (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode())
    os.replace(tmp, path)


def append_line(path, line):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    with os.fdopen(fd, "a", encoding="utf-8") as f:
        f.write(line.rstrip("\n") + "\n")


def log_event(p, t, who, text):
    append_line(p.log, "%s  %-24s %s" % (clock(t), who, text))


def launcher(entrypoint):
    return {"cli": "cli", "claude-desktop": "desktop"}.get(entrypoint or "", entrypoint or "?")


def sha256_file(path):
    try:
        with open(path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()
    except OSError:
        return None


# ----------------------------------------------------------------------------------------------
# The hook


class HookRun:
    def __init__(self, p, event):
        self.p = p
        self.event = event
        self.t0 = now()
        self.base = os.path.join(p.records, "%d-%d-%s" % (int(self.t0 * 1e6), os.getpid(), event))
        self.record = {}
        self.payload = None

    def who(self):
        payload = self.payload if isinstance(self.payload, dict) else {}
        session = (payload.get("session_id") or os.environ.get("CLAUDE_CODE_SESSION_ID") or "?")[:8]
        return "%s %s" % (launcher(os.environ.get("CLAUDE_CODE_ENTRYPOINT")), session)

    def save(self):
        write_json_atomic(self.base + ".json", self.record)

    def hold_event(self, kind, **fields):
        t = now()
        entry = {"t": t, "elapsed_s": round(t - self.hold_start, 3), "kind": kind}
        entry.update(fields)
        self.record.setdefault("hold_events", []).append(entry)
        try:
            self.save()
            text = "HOLD %s at %.1fs" % (kind, entry["elapsed_s"])
            if fields:
                text += " " + json.dumps(fields, ensure_ascii=False)
            log_event(self.p, t, self.who(), text)
        except OSError:
            pass


def tool_summary(payload):
    tool = payload.get("tool_name")
    if not tool:
        return ""
    text = tool
    tool_input = payload.get("tool_input")
    if isinstance(tool_input, dict) and isinstance(tool_input.get("command"), str):
        command = " ".join(tool_input["command"].split())
        text += " `%s`" % (command[:60] + ("…" if len(command) > 60 else ""))
    return text


def hook_summary(event, payload):
    parts = []
    for key in ("source", "reason", "notification_type", "trigger", "permission_mode"):
        if isinstance(payload.get(key), str):
            parts.append("%s=%s" % (key, payload[key]))
    summary = tool_summary(payload)
    if summary:
        parts.insert(0, summary)
    if event == "UserPromptSubmit" and isinstance(payload.get("prompt"), str):
        prompt = " ".join(payload["prompt"].split())
        parts.insert(0, "prompt=%s" % json.dumps(prompt[:50] + ("…" if len(prompt) > 50 else "")))
    return " ".join(parts)


def claim_control(p, tool):
    """Takes the armed hold if it is for `tool`. One request only: the file is renamed away."""
    try:
        with open(p.control, encoding="utf-8") as f:
            control = json.load(f)
    except (OSError, ValueError):
        return None
    if now() - float(control.get("armed_at", 0)) > ARM_TTL:
        try:
            os.rename(p.control, "%s.expired-%d" % (p.control, os.getpid()))
            log_event(p, now(), "control", "armed hold expired unused (armed over %d min ago): dropped" % (ARM_TTL // 60))
        except OSError:
            pass
        return None
    if control.get("tool") not in (tool, "*"):
        return None
    claimed = "%s.used-%d" % (p.control, os.getpid())
    try:
        os.rename(p.control, claimed)
    except OSError:
        return None  # another request took it
    return control


def permission_request(run):
    payload = run.payload if isinstance(run.payload, dict) else {}
    tool = payload.get("tool_name")
    control = claim_control(run.p, tool)
    if control is None:
        run.record["permission"] = {"armed": False, "printed": "{}"}
        run.save()
        log_event(run.p, now(), run.who(), "PermissionRequest %s: not armed, printed {} at once" % (tool_summary(payload) or tool))
        return "{}"

    hold = float(control.get("hold", 0))
    answer = control.get("answer", "object")
    run.record["permission"] = {"armed": True, "control": control}
    run.hold_start = now()
    parent = os.getppid()

    def on_signal(signum, _frame):
        run.hold_event("signal", signal=signal.Signals(signum).name)
        os._exit(0)

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGPIPE):
        signal.signal(sig, on_signal)

    run.hold_event("start", hold_s=hold, answer=answer, tool=tool_summary(payload) or tool)
    next_tick = 5.0
    parent_gone = False
    while True:
        elapsed = now() - run.hold_start
        if elapsed >= hold:
            break
        if not parent_gone and os.getppid() != parent:
            parent_gone = True
            run.hold_event("parent-gone")
        if elapsed >= next_tick:
            run.hold_event("tick")
            next_tick += 5.0
        time.sleep(min(0.2, max(0.01, hold - elapsed)))

    body = answer_body(answer, payload)
    text = "" if body is None else json.dumps(body, ensure_ascii=False)
    try:
        if text:
            sys.stdout.write(text)
        sys.stdout.flush()
        os.close(1)  # close stdout now, so a reader sees the end of the output at once
        run.hold_event("answered", answer=answer, printed=text or "(nothing)")
    except OSError as err:
        run.hold_event("write-failed", answer=answer, error=type(err).__name__)
    return None  # already printed


def run_hook(event):
    p = Paths(hook_root())
    data = b""
    try:
        data = sys.stdin.buffer.read()
    except OSError:
        pass
    if not os.path.isdir(p.records) or os.path.exists(p.closed):
        # After cleanup: behave like no hook at all, for a session still open with the hooks loaded.
        if event == "PermissionRequest":
            sys.stdout.write("{}")
        return
    run = HookRun(p, event)
    t_read = now()
    try:
        run.payload = json.loads(data.decode("utf-8")) if data else None
    except ValueError:
        run.payload = None
    names = sorted(k for k in os.environ if k.startswith("CLAUDE") or k.startswith("ANTHROPIC"))
    run.record = {
        "hook": event,
        "start": run.t0,
        "stdin_read": t_read,
        "payload_bytes": len(data),
        "pid": os.getpid(),
        "ppid": os.getppid(),
        "env_names": names,
        "env": {k: os.environ[k] for k in ENV_VALUES if k in os.environ},
        "stdin_file": os.path.basename(run.base) + ".stdin",
    }
    try:
        write_private(run.base + ".stdin", data, exclusive=True)
        run.save()
        payload = run.payload if isinstance(run.payload, dict) else {}
        log_event(p, run.t0, run.who(), "%s %s" % (event, hook_summary(event, payload)))
    except OSError:
        pass

    out = None
    if event == "PermissionRequest":
        try:
            out = permission_request(run)
        except Exception as err:  # never break the session
            out = "{}"
            run.record["error"] = repr(err)
    if out:
        sys.stdout.write(out)
        sys.stdout.flush()
    run.record["finish"] = now()
    try:
        run.save()
    except OSError:
        pass


# ----------------------------------------------------------------------------------------------
# Setup


def hook_command(p, event):
    # If the script is gone (after `purge`), exit 0 quietly: Python's own exit 2 for a missing
    # file would block tools on PreToolUse, drop the prompt on UserPromptSubmit and keep a turn
    # going on Stop.
    script = shlex.quote(p.script)
    neutral = "printf '{}'; " if event == "PermissionRequest" else ""
    return "[ -f %s ] || { %sexit 0; }; exec /usr/bin/python3 -I %s hook %s" % (script, neutral, script, event)


def hooks_config(p):
    hooks = {}
    for event in HOOK_EVENTS:
        timeout = PERMISSION_TIMEOUT if event == "PermissionRequest" else OTHER_TIMEOUT
        hooks[event] = [{"hooks": [{"type": "command", "command": hook_command(p, event), "timeout": timeout}]}]
    return hooks


def cmd_setup(args):
    desktop = "--desktop" in args
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.exists("/usr/bin/python3"):
        die("/usr/bin/python3 is missing: install the Xcode Command Line Tools first")
    for d in (p.root, p.bin, p.config, p.play_cli, p.capture, p.records):
        os.makedirs(d, exist_ok=True)
    for d in (p.root, p.capture, p.records, p.config):
        os.chmod(d, 0o700)
    shutil.copyfile(os.path.realpath(__file__), p.script)
    os.chmod(p.script, 0o700)

    settings = {"permissions": PERMISSIONS, "hooks": hooks_config(p), "dialogExpiry": DIALOG_EXPIRY}
    write_json_atomic(os.path.join(p.config, "settings.json"), settings)
    print(
        "terminal sessions: CLAUDE_CONFIG_DIR=%s, %d hooks, default permission mode, dialogExpiry %s"
        % (p.config, len(HOOK_EVENTS), DIALOG_EXPIRY)
    )

    sample = "apple banana cherry\n"
    for play in (p.play_cli,) + ((p.play_desktop,) if desktop else ()):
        os.makedirs(play, exist_ok=True)
        notes = os.path.join(play, "notes.txt")
        if not os.path.exists(notes):
            with open(notes, "w") as f:
                f.write(sample)
    if desktop:
        os.makedirs(os.path.dirname(p.desktop_settings), exist_ok=True)
        write_json_atomic(p.desktop_settings, {"permissions": PERMISSIONS, "hooks": hooks_config(p)})
        print("Desktop sessions: project hooks and the default permission mode in %s" % p.desktop_settings)

    info = {}
    if os.path.exists(p.setup_info):
        with open(p.setup_info) as f:
            info = json.load(f)
    info.setdefault("created", now())
    info.setdefault("real_settings_sha256", sha256_file(os.path.join(REAL_CLAUDE_DIR, "settings.json")))
    info["desktop"] = desktop or info.get("desktop", False)
    info["claude_version"] = claude_version()
    write_json_atomic(p.setup_info, info)
    append_line(p.log, "%s  setup done (desktop hooks: %s)" % (clock(now()), "yes" if info["desktop"] else "no"))
    print("capture: %s" % p.capture)
    print("Claude Code: %s" % (info["claude_version"] or "not found on PATH"))
    print("next: run `%s watch` in its own tab" % display_self())


def claude_version():
    claude = shutil.which("claude")
    if not claude:
        return None
    try:
        # --version reads no config.
        out = subprocess.run([claude, "--version"], capture_output=True, text=True, timeout=20)
        # Keep only a version number, so nothing else it prints reaches the capture.
        found = re.search(r"\d+\.\d+\.\d+", out.stdout or "")
        return found.group(0) if found else None
    except (OSError, subprocess.SubprocessError):
        return None


# The keychain: the isolated login must never be signed out of your normal item (RPL-P5 review).
KEYCHAIN_SERVICE = "Claude Code-credentials"


def keychain_items():
    """Names of Claude Code's keychain items, from `security dump-keychain` without -d: attributes
    only, never a secret. Everything else in the keychain is discarded unread."""
    try:
        out = subprocess.run(["/usr/bin/security", "dump-keychain"], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError):
        return None
    names = set()
    for block in out.stdout.split("keychain: ")[1:]:
        svce = re.search(r'"svce"<blob>="([^"]*)"', block)
        if svce and svce.group(1).startswith(KEYCHAIN_SERVICE):
            names.add(svce.group(1))
    return names


def keychain_snapshot(p):
    """Before the first sign-in: which Claude Code items exist."""
    path = os.path.join(p.capture, "keychain.json")
    if os.path.exists(path):
        return
    names = keychain_items()
    if names is None:
        die("could not read the keychain's item names (security dump-keychain); not starting a sign-in")
    write_json_atomic(path, {"t": now(), "items": sorted(names)})


# The first Claude Code version known to keep a CLAUDE_CONFIG_DIR login in its own keychain item.
MIN_ISOLATED_LOGIN = (2, 1, 332)


def expected_keychain_item(p):
    """The name Claude Code is expected to give a CLAUDE_CONFIG_DIR login (undocumented): the
    service name, a dash and the first 8 hex digits of the sha256 of the folder."""
    return "%s-%s" % (KEYCHAIN_SERVICE, hashlib.sha256(p.config.encode()).hexdigest()[:8])


def probe_keychain_item(p):
    """The probe login's own item: exactly one suffixed item that appeared after the snapshot, with
    the expected name. Otherwise None, and the login is not signed out (it could be your normal
    item)."""
    try:
        with open(os.path.join(p.capture, "keychain.json"), encoding="utf-8") as f:
            before = set(json.load(f).get("items", []))
    except (OSError, ValueError):
        return None
    names = keychain_items()
    if names is None:
        return None
    new = [n for n in names if n not in before and n != KEYCHAIN_SERVICE]
    return new[0] if len(new) == 1 and new[0] == expected_keychain_item(p) else None


def display_self():
    return "docs/probes/scripts/m3probe.py"


def require_setup(p):
    if not os.path.isdir(p.records):
        die("not set up: run `%s setup` first" % display_self())
    if os.path.exists(p.closed):
        die("cleanup already ran: the capture is closed")


# ----------------------------------------------------------------------------------------------
# Running a terminal session


def cmd_cli(args):
    p = Paths(default_root())
    require_setup(p)
    claude = shutil.which("claude")
    if not claude:
        die("claude is not on PATH")
    found = claude_version()
    version = tuple(int(x) for x in found.split(".")) if found else None
    if not version or version < MIN_ISOLATED_LOGIN:
        die("Claude Code %s is older than %s, the first version known to keep a CLAUDE_CONFIG_DIR login in its own keychain item: not starting a sign-in that could replace your normal login" % (
            found or "?", ".".join(map(str, MIN_ISOLATED_LOGIN))))
    env = {k: v for k, v in os.environ.items() if not (k.startswith("CLAUDE") or k == "CLAUDECODE")}
    env["CLAUDE_CONFIG_DIR"] = p.config
    env["DISABLE_AUTOUPDATER"] = "1"
    argv = [claude]
    if "--bypass" in args:
        argv += ["--permission-mode", "bypassPermissions"]
    keychain_snapshot(p)
    os.chdir(p.play_cli)
    print("starting Claude Code in %s with CLAUDE_CONFIG_DIR=%s%s" % (p.play_cli, p.config, " (bypass permissions)" if "--bypass" in args else ""))
    os.execve(claude, argv, env)


# ----------------------------------------------------------------------------------------------
# Watching, holds and notes


def cmd_watch(_args):
    p = Paths(default_root())
    require_setup(p)
    print("following %s (Ctrl+C to stop)" % p.log)
    pos = 0
    try:
        size = os.path.getsize(p.log)
        pos = max(0, size - 4000)
    except OSError:
        pass
    try:
        while True:
            try:
                with open(p.log, encoding="utf-8", errors="replace") as f:
                    f.seek(pos)
                    chunk = f.read()
                    pos = f.tell()
                if chunk:
                    sys.stdout.write(chunk)
                    sys.stdout.flush()
            except OSError:
                pass
            time.sleep(0.25)
    except KeyboardInterrupt:
        pass


def cmd_hold(args):
    p = Paths(default_root())
    require_setup(p)
    tool = "Bash"
    if "--tool" in args:
        i = args.index("--tool")
        tool = args[i + 1]
        args = args[:i] + args[i + 2 :]
    if len(args) != 2 or not valid_answer(args[1]):
        die("usage: hold SECONDS {%s,question:LABEL,question-raw:LABEL} [--tool NAME]" % ",".join(ANSWERS))
    if args[1].startswith(QUESTION_ANSWERS) and tool != "AskUserQuestion":
        die("question answers are for --tool AskUserQuestion")
    hold = float(args[0])
    if not 0 <= hold <= MAX_HOLD:
        die("hold must be 0 to %d seconds (the hook's timeout is %d s)" % (MAX_HOLD, PERMISSION_TIMEOUT))
    control = {"hold": hold, "answer": args[1], "tool": tool, "armed_at": now()}
    write_json_atomic(p.control, control)
    log_event(p, now(), "control", "ARMED: next %s permission request: hold %gs, then %s" % (tool, hold, args[1]))
    print("armed: the next %s permission request is held %g s, then answered %s" % (tool, hold, args[1]))


def cmd_disarm(_args):
    p = Paths(default_root())
    require_setup(p)
    try:
        os.remove(p.control)
        log_event(p, now(), "control", "DISARMED")
        print("disarmed")
    except OSError:
        print("nothing was armed")


def cmd_note(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) < 2:
        die('usage: note STEP "what you saw"')
    t = now()
    append_line(p.notes, json.dumps({"t": t, "step": args[0], "text": " ".join(args[1:])}, ensure_ascii=False))
    log_event(p, t, "note", "%s: %s" % (args[0], " ".join(args[1:])))
    print("noted")


# ----------------------------------------------------------------------------------------------
# Sessions and messages


def load_records(p):
    records = []
    try:
        names = sorted(os.listdir(p.records))
    except OSError:
        return records
    for name in names:
        if not name.endswith(".json"):
            continue
        try:
            with open(os.path.join(p.records, name), encoding="utf-8") as f:
                record = json.load(f)
        except (OSError, ValueError):
            continue
        payload = None
        stdin_file = record.get("stdin_file")
        if stdin_file:
            try:
                with open(os.path.join(p.records, stdin_file), "rb") as f:
                    payload = json.loads(f.read().decode("utf-8"))
            except (OSError, ValueError):
                payload = None
        record["_payload"] = payload if isinstance(payload, dict) else {}
        records.append(record)
    records.sort(key=lambda r: r.get("start", 0))
    return records


def pid_alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def socket_problem(path, claude_pid):
    """Why `path` is not this session's own live inbox socket, or None."""
    if not path or not os.path.isabs(path):
        return "no socket path"
    name = os.path.basename(path)
    if not claude_pid or name != "%s.sock" % claude_pid:
        return "socket not named after the session's process (inherited?)"
    try:
        st = os.lstat(path)
    except OSError:
        return "socket missing"
    if not stat.S_ISSOCK(st.st_mode) or st.st_uid != os.getuid():
        return "not a socket of this user's"
    if not pid_alive(int(claude_pid)):
        return "session process has exited"
    return None


def sessions(p):
    by_id = {}
    for r in load_records(p):
        payload = r["_payload"]
        sid = payload.get("session_id") or r.get("env", {}).get("CLAUDE_CODE_SESSION_ID")
        if not sid:
            continue
        env = r.get("env", {})
        s = by_id.setdefault(sid, {"session_id": sid, "first": r["start"]})
        s["last"] = r["start"]
        s["last_hook"] = r["hook"]
        if env.get("CLAUDE_CODE_ENTRYPOINT"):
            s["launcher"] = launcher(env["CLAUDE_CODE_ENTRYPOINT"])
        if env.get("CLAUDE_CODE_MESSAGING_SOCKET") and not payload.get("agent_id"):
            s["socket"] = env["CLAUDE_CODE_MESSAGING_SOCKET"]
            s["claude_pid"] = env.get("CLAUDE_PID")
        if payload.get("permission_mode"):
            s["mode"] = payload["permission_mode"]
        if payload.get("cwd"):
            s["cwd"] = payload["cwd"]
        if payload.get("transcript_path"):
            s["transcript_path"] = payload["transcript_path"]
        if r["hook"] == "SessionEnd":
            s["ended"] = True
    own = os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET")
    for s in by_id.values():
        s["problem"] = socket_problem(s.get("socket"), s.get("claude_pid"))
        # Only ever message the probe's own sessions, never the session this command runs in.
        if not str(s.get("cwd", "")).startswith(p.root + os.sep):
            s["problem"] = "not a session in the probe folder"
        elif own and s.get("socket") == own:
            s["problem"] = "the session this command runs in"
    return sorted(by_id.values(), key=lambda s: s["last"])


def cmd_sessions(_args):
    p = Paths(default_root())
    require_setup(p)
    rows = sessions(p)
    if not rows:
        print("no sessions seen yet")
    for s in rows:
        print(
            "%s  %-8s %-18s last %s (%s)  %s"
            % (
                s["session_id"],
                s.get("launcher", "?"),
                s.get("mode", "mode ?"),
                clock(s["last"]),
                s.get("last_hook"),
                "inbox ok" if not s["problem"] else "no inbox: " + s["problem"],
            )
        )


def message_line(text):
    # The line Claude Code's cross-session messaging reads, as RPL-3 posts it. No auth line: an
    # ordinary peer, like Nakama.
    body = {"type": "user", "message": {"role": "user", "content": text}}
    return json.dumps(body, ensure_ascii=False, separators=(",", ":")) + "\n"


def cmd_send(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) < 2:
        die('usage: send {cli,desktop,SESSION_ID_PREFIX} "text"')
    target, text = args[0], " ".join(args[1:])
    candidates = [s for s in sessions(p) if not s["problem"]]
    if target in ("cli", "desktop"):
        candidates = [s for s in candidates if s.get("launcher") == target]
    else:
        candidates = [s for s in candidates if s["session_id"].startswith(target)]
    if not candidates:
        die("no live %s session with an inbox socket: start one and send it a prompt first (see `sessions`)" % target, 1)
    if len(candidates) > 1:
        listed = "\n".join("  %s  %s  mode %s" % (c["session_id"][:8], c.get("launcher"), c.get("mode", "?")) for c in candidates)
        die("%d live sessions match %s; send by session id prefix instead:\n%s" % (len(candidates), target, listed), 1)
    s = candidates[0]
    line = message_line(text)
    entry = {"t": now(), "session_id": s["session_id"], "launcher": s.get("launcher"), "mode": s.get("mode"), "text": text, "socket": s["socket"]}
    reply = b""
    try:
        conn = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        conn.settimeout(2)
        conn.connect(s["socket"])
        conn.sendall(line.encode("utf-8"))
        entry["written"] = now()
        # The socket is not expected to answer; record anything it does say within 3 s.
        conn.settimeout(3)
        try:
            while len(reply) < 65536:
                chunk = conn.recv(4096)
                if not chunk:
                    entry["closed_by_session"] = now()
                    break
                reply += chunk
        except socket.timeout:
            pass
        conn.close()
    except OSError as err:
        entry["error"] = "%s: %s" % (type(err).__name__, err)
    entry["reply"] = reply.decode("utf-8", "replace") if reply else None
    append_line(p.sent, json.dumps(entry, ensure_ascii=False))
    status = "error " + entry["error"] if "error" in entry else ("reply %r" % entry["reply"] if reply else "no reply")
    log_event(p, entry["t"], "%s %s" % (s.get("launcher"), s["session_id"][:8]), "SENT (mode %s) %s: %s" % (s.get("mode", "?"), json.dumps(text, ensure_ascii=False), status))
    print("sent to %s session %s (mode %s): %s" % (s.get("launcher"), s["session_id"][:8], s.get("mode", "?"), status))
    if "error" in entry:
        sys.exit(1)


# ----------------------------------------------------------------------------------------------
# Status, collect, cleanup


def cmd_status(_args):
    p = Paths(default_root())
    print("root: %s" % p.root)
    if not os.path.isdir(p.records):
        print("not set up")
        return
    n = len([x for x in os.listdir(p.records) if x.endswith(".json")])
    print("records: %d" % n)
    print("terminal hooks: %s" % ("yes" if os.path.exists(os.path.join(p.config, "settings.json")) else "no"))
    print("Desktop hooks: %s" % ("yes (%s)" % p.desktop_settings if os.path.exists(p.desktop_settings) else "no"))
    try:
        with open(p.control) as f:
            control = json.load(f)
        age = now() - float(control.get("armed_at", 0))
        state = "expired, will be dropped" if age > ARM_TTL else "expires in %d s" % (ARM_TTL - age)
        print("armed: hold %gs then %s for %s (%s; `disarm` clears it)" % (control.get("hold", 0), control.get("answer"), control.get("tool"), state))
    except (OSError, ValueError):
        print("armed: nothing")
    check_real_files(p)


def check_real_files(p):
    try:
        with open(p.setup_info) as f:
            info = json.load(f)
    except (OSError, ValueError):
        return
    before = info.get("real_settings_sha256")
    after = sha256_file(os.path.join(REAL_CLAUDE_DIR, "settings.json"))
    print("~/.claude/settings.json: %s" % ("unchanged since setup" if before == after else "CHANGED since setup (by something else: this kit never writes it)"))
    try:
        with open(REAL_CLAUDE_JSON, encoding="utf-8") as f:
            real = json.load(f)
        names = [k for k in (real.get("projects") or {}) if k.startswith(p.root)]
        print("~/.claude.json entries for the probe folders: %s" % (", ".join(os.path.relpath(k, p.root) for k in names) or "none"))
    except (OSError, ValueError):
        pass


def safe_name(text):
    return "".join(c if c.isalnum() or c in "-_." else "_" for c in text)


def cmd_collect(_args):
    p = Paths(default_root())
    require_setup(p)
    os.makedirs(p.transcripts, mode=0o700, exist_ok=True)
    manifest = []
    seen = set()
    for s in sessions(p):
        path = s.get("transcript_path")
        if not path or path in seen or not path.endswith(".jsonl"):
            continue
        seen.add(path)
        label = "%s-%s" % (s.get("launcher", "unknown"), s["session_id"])
        dest = os.path.join(p.transcripts, safe_name(label) + ".jsonl")
        entry = {"session_id": s["session_id"], "launcher": s.get("launcher"), "source": path, "copy": os.path.basename(dest)}
        try:
            # Copy to a temporary name first, so a failed copy never replaces an earlier one.
            shutil.copyfile(path, dest + ".new")
            os.chmod(dest + ".new", 0o600)
            os.replace(dest + ".new", dest)
        except OSError as err:
            if os.path.isfile(dest):
                # Collected on an earlier day, gone since (or unreadable now): keep that copy.
                entry["note"] = "source unreadable now (%s); kept the earlier copy" % err
            else:
                entry["error"] = str(err)
        if os.path.isfile(dest):
            with open(dest, "rb") as f:
                entry["lines"] = sum(1 for _ in f)
        side = path[: -len(".jsonl")]
        side_dest = os.path.join(p.transcripts, safe_name(label))
        if os.path.isdir(side):  # sub-agent transcripts and tool results
            try:
                if os.path.exists(side_dest + ".new"):
                    shutil.rmtree(side_dest + ".new")
                shutil.copytree(side, side_dest + ".new")
                if os.path.exists(side_dest):
                    shutil.rmtree(side_dest)
                os.rename(side_dest + ".new", side_dest)
            except (OSError, shutil.Error) as err:
                entry["side_dir_error"] = str(err)
        if os.path.isdir(side_dest):
            entry["side_dir"] = os.path.basename(side_dest)
        manifest.append(entry)
    write_json_atomic(os.path.join(p.transcripts, "manifest.json"), manifest)
    for e in manifest:
        status = ("%d lines" % e["lines"]) if "lines" in e else e.get("error")
        print("%-8s %s  %s%s" % (e.get("launcher"), e["session_id"][:8], status, ("  (" + e["note"] + ")") if "note" in e else ""))
    print("copied %d transcripts to %s" % (len(manifest), p.transcripts))


def ask(question):
    try:
        return input(question + " [y/N] ").strip().lower() in ("y", "yes")
    except EOFError:
        return False


def project_slug(path):
    # Claude Code's folder name under projects/: the path with every non-alphanumeric character
    # replaced by "-" (paths over 200 characters are shortened and hashed; the probe's are not).
    return "".join(c if c.isalnum() and c.isascii() else "-" for c in path)


UUID_RE = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")


def is_session_id(sid):
    """Claude Code session ids are lowercase UUIDs. Nothing else is ever put in a delete path."""
    return isinstance(sid, str) and UUID_RE.fullmatch(sid) is not None


def desktop_sessions(p):
    """The probe's Desktop sessions: seen by the hooks, launched by Desktop, run in play-desktop."""
    return [
        s
        for s in sessions(p)
        if s.get("launcher") == "desktop"
        and (s.get("cwd") == p.play_desktop or str(s.get("cwd", "")).startswith(p.play_desktop + os.sep))
    ]


def copied_transcripts(p):
    """Session id -> size of its transcript copy in capture/transcripts."""
    try:
        with open(os.path.join(p.transcripts, "manifest.json"), encoding="utf-8") as f:
            manifest = json.load(f)
    except (OSError, ValueError):
        return {}
    sizes = {}
    for entry in manifest:
        copy = os.path.join(p.transcripts, entry.get("copy", ""))
        if "error" not in entry and os.path.isfile(copy):
            sizes[entry["session_id"]] = os.path.getsize(copy)
    return sizes


def desktop_transcripts(p):
    """Exactly the transcripts Claude Code wrote under ~/.claude/projects for the probe's Desktop
    sessions: `<projects>/<slug of play-desktop>/<session id>.jsonl` and its `<session id>/`
    folder (sub-agents, tool results), for each session the hooks saw. Nothing else qualifies.
    Returns (paths to delete, reasons some were kept)."""
    projects = os.path.join(REAL_CLAUDE_DIR, "projects")
    copies = copied_transcripts(p)
    delete, kept = [], []
    for s in desktop_sessions(p):
        sid = s["session_id"]
        if not is_session_id(sid):
            kept.append("%r: not a session id (UUID)" % (sid,))
            continue
        path = s.get("transcript_path")
        if not path:
            kept.append("%s: no transcript path in the hooks" % sid)
            continue
        folder = os.path.join(projects, project_slug(s["cwd"]))
        expected = os.path.join(folder, sid + ".jsonl")
        if os.path.realpath(path) != os.path.realpath(expected) or os.path.islink(path):
            kept.append("%s: transcript %s is not %s" % (sid, path, expected))
            continue
        if not os.path.isfile(expected):
            continue  # already gone
        if sid not in copies or copies[sid] < os.path.getsize(expected):
            kept.append("%s: no complete copy in capture/transcripts (run collect)" % sid)
            continue
        delete.append(expected)
        side = os.path.join(folder, sid)
        if os.path.isdir(side) and not os.path.islink(side):
            delete.append(side)
    return delete, kept


def desktop_other_files(p):
    """Other per-session files under ~/.claude named after a probe Desktop session's id (file
    history and the like). Listed separately from the transcripts."""
    ids = [s["session_id"] for s in desktop_sessions(p) if is_session_id(s["session_id"])]
    found = []
    if ids and os.path.isdir(REAL_CLAUDE_DIR):
        for top in sorted(os.listdir(REAL_CLAUDE_DIR)):
            sub = os.path.join(REAL_CLAUDE_DIR, top)
            if top == "projects" or not os.path.isdir(sub) or os.path.islink(sub):
                continue
            for name in sorted(os.listdir(sub)):
                if any(name == sid or name.startswith(sid + ".") or name.startswith(sid + "-") for sid in ids):
                    found.append(os.path.join(sub, name))
    return found


def remove(path):
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    elif os.path.lexists(path):
        os.remove(path)


def cmd_cleanup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.isdir(p.root):
        print("nothing to clean: %s does not exist" % p.root)
        return
    # 1. Stop the hooks first.
    if os.path.exists(p.desktop_settings):
        remove(os.path.dirname(p.desktop_settings))
        print("removed the Desktop project hooks (%s)" % p.desktop_settings)
    try:
        os.remove(p.control)
    except OSError:
        pass
    # 2. Keep the transcripts.
    if os.path.isdir(p.records) and not os.path.exists(p.closed):
        cmd_collect([])
    # 3. The isolated login.
    claude = shutil.which("claude")
    if claude and os.path.isdir(p.config):
        env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        env["CLAUDE_CONFIG_DIR"] = p.config
        # Account details stay off the screen and out of the capture: neither `auth status` nor
        # the logout's own output is printed.
        print("the probe's separate login lives in CLAUDE_CONFIG_DIR=%s" % p.config)
        if not probe_keychain_item(p):
            print("  NOT signing out: no keychain item can be shown to be the probe's own (no snapshot from before the "
                  "sign-in, or not exactly one new item with the expected name since). Remove it by hand: Keychain Access > login > search "
                  "\"Claude Code-credentials-\" > the item created during the probe > Delete. Never delete the item named "
                  "exactly \"Claude Code-credentials\": that is your normal login.")
        elif ask("Sign that separate login out (claude auth logout with CLAUDE_CONFIG_DIR set; your normal login is not touched)?"):
            out = subprocess.run([claude, "auth", "logout"], env=env, capture_output=True, text=True)
            print("  signed out" if out.returncode == 0 else "  claude auth logout failed (exit %d)" % out.returncode)
    # 4. The probe's own folders, except capture/ and bin/: a session still open with the hooks
    # loaded keeps running bin/m3probe.py, which now does nothing (`purge` removes it).
    if os.path.isdir(p.capture):
        write_private(p.closed, b"")
    for path in (p.config, p.play_cli, p.play_desktop):
        if os.path.lexists(path):
            remove(path)
            print("removed %s" % path)
    # 5. The probe Desktop sessions' transcripts under ~/.claude/projects, exactly those.
    delete, kept = desktop_transcripts(p)
    for reason in kept:
        print("kept (not deleted): " + reason)
    if delete:
        print("The probe's Desktop sessions' transcripts under ~/.claude/projects (copied to capture/transcripts). Only these would be deleted:")
        for path in delete:
            print("  " + path)
        parents = sorted({os.path.dirname(path) for path in delete})
        print("Then each of these project folders is removed too, only if nothing else is left in it:")
        for folder in parents:
            print("  " + folder)
        if ask("Delete exactly these %d paths, and the folders above if then empty?" % len(delete)):
            folders = set()
            for path in delete:
                remove(path)
                folders.add(os.path.dirname(path))
                print("  deleted " + path)
            for folder in sorted(folders):
                try:
                    os.rmdir(folder)  # only if nothing else is left in it
                    print("  removed the now empty " + folder)
                except OSError:
                    pass
    else:
        print("no probe Desktop transcripts to delete under ~/.claude/projects")
    # 6. Other per-session files, named after those sessions' ids.
    others = desktop_other_files(p)
    if others:
        print("Other files Claude Code keeps under ~/.claude for those sessions, named after their ids:")
        for path in others:
            print("  " + path)
        if ask("Delete exactly these %d paths too?" % len(others)):
            for path in others:
                remove(path)
                print("  deleted " + path)
    check_real_files(p)
    append_line(p.log, "%s  cleanup done" % clock(now()))
    print("kept for the analysis: %s (run `purge` after it)" % p.capture)


def cmd_purge(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.isdir(p.root):
        print("nothing to purge")
        return
    if os.path.isdir(p.config) or os.path.isdir(p.play_cli):
        die("run cleanup first")
    if ask("Delete %s and every capture in it?" % p.root):
        shutil.rmtree(p.root)
        print("deleted %s" % p.root)


COMMANDS = {
    "setup": cmd_setup,
    "cli": cmd_cli,
    "watch": cmd_watch,
    "hold": cmd_hold,
    "disarm": cmd_disarm,
    "sessions": cmd_sessions,
    "send": cmd_send,
    "note": cmd_note,
    "status": cmd_status,
    "collect": cmd_collect,
    "cleanup": cmd_cleanup,
    "purge": cmd_purge,
}


def main(argv):
    if len(argv) >= 2 and argv[0] == "hook":
        try:
            run_hook(argv[1])
        except Exception:
            if argv[1] == "PermissionRequest":
                sys.stdout.write("{}")
        return 0
    if not argv or argv[0] not in COMMANDS:
        print("usage: m3probe.py COMMAND\n\nCommands" + __doc__.split("Commands", 1)[1].split("The capture is private", 1)[0].rstrip())
        return 2
    os.umask(0o077)
    COMMANDS[argv[0]](argv[1:])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
