#!/usr/bin/python3 -I
"""RPL-P6: two more routes for a reply from Nakama to reach a session as the user's own input.

Steps: docs/probes/RPL-P6-desktop-pipe-and-tty.md. Standard library only, Python 3.9 (macOS's
/usr/bin/python3). No compiled helper.

Route 1, Claude Desktop through a private Chromium debugging pipe: closed. Desktop refuses to start
with a debugging switch (`asar-check` shows where, read-only; `desktop-pipe-check` confirms it on a
separate throwaway copy with its own profile, never on your running Desktop).

Route 2, terminal sessions through TIOCSTI: `ioctl(tty, TIOCSTI, byte)` pushes one byte into a
terminal's input queue, as if typed. Unprivileged it works only on the caller's own controlling
terminal; as root, on any. `tty-plan` checks the gates and writes a one-shot plan; you run the
printed `sudo … tty-push PLAN` yourself.

Root runs only a root-owned copy, /usr/local/libexec/nakama-rpl6/rpl6probe.py, that you install
with sudo (`setup` prints the lines), with a Python whose files only root can change. Under sudo,
`tty-push` acts as you and takes root only for the TIOCSTI ioctl itself.

Everything else lives in one throwaway folder, ~/nakama-rpl6-probe (RPL6_PROBE_ROOT overrides it):

    bin/                a copy of this file: the hooks run it
    config/             CLAUDE_CONFIG_DIR for terminal sessions, with the probe's hooks
    play-cli/           the folder terminal sessions run in
    capture/            hook records, the live log, notes, plans, pushes, transcripts
    desktop-profile/    the throwaway Desktop copy's own profile (`desktop-pipe-check` only)

It never writes to ~/.claude, ~/.claude.json, ~/.nakama or ~/Library/Application Support/Claude,
and never posts to, types into or presses anything in a session outside the probe folder.

Commands (run from a terminal app, not inside a Claude session):

    setup                       create the folders and hooks
    cli [--bypass]              start an isolated terminal Claude Code in play-cli
    watch                       follow the live log
    sessions                    list the sessions the hooks have seen, with pid, tty, terminal
    note STEP TEXT              add a timestamped observation
    asar-check                  read Desktop's app.asar (read-only): the debug-switch refusal
    desktop-pipe-check          start a separate Desktop copy with --remote-debugging-pipe and an
                                isolated profile; expected: it refuses to start
    tiocsti-self                TIOCSTI without root: own terminal (expected ok), another (refused)
    tty-plan TARGET (--text T | --paste T | --keys K) --case LABEL [--expect idle|question]
                                check the gates and write a one-shot plan (valid 120 s); prints
                                the sudo command to run. TARGET is cli or a session id prefix
    tty-push PLAN [--unprivileged]
                                (under sudo, from the root-owned copy) re-check the plan's text
                                and every gate, push the bytes, drop root, wait for the hook.
                                --unprivileged tries without root
    idle SESSION_ID             the hooks' view of the session: idle, question, or why not
    report                      print a redacted timeline: pushes, transcript lines, hook prompts
    cleanup                     remove the hooks, sign the isolated login out (only when its
                                keychain item is provably not your normal one)
    purge                       delete the whole folder (after the analysis)
    selftest                    check the gates, encodings and plan rules without a session
    hook EVENT                  (the hook command itself; reads the payload on stdin)
"""

import contextlib
import ctypes
import ctypes.util
import datetime
import fcntl
import hashlib
import json
import os
import pty
import pwd
import re
import select
import shlex
import shutil
import signal
import stat
import struct
import subprocess
import sys
import tempfile
import termios
import time
import uuid

HOOK_EVENTS = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "Notification",
    "Stop",
    "SessionEnd",
]
HOOK_TIMEOUT = 15
# `touch`, `sleep` and `ping` run without a prompt, so "did it act" shows as the command running
# and a busy turn needs no permission; anything else still asks (R1 needs one).
PERMISSIONS = {"defaultMode": "default", "allow": ["Bash(touch:*)", "Bash(sleep:*)", "Bash(ping:*)"]}
ENV_VALUES = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_PID",
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CONFIG_DIR",
]
PLAN_TTL = 120
MAX_TEXT = 2000
CHUNK = 32
QUEUE_HIGH = 64
CONFIRM_WAIT = 30
QUESTION_TOOL = "AskUserQuestion"
DESKTOP_APP = "/Applications/Claude.app"
DESKTOP_ANALYSED = "18.35363.2"
PASTE_START = b"\x1b[200~"
PASTE_END = b"\x1b[201~"
KEYS = {
    "enter": b"\r",
    "tab": b"\t",
    "esc": b"\x1b",
    "space": b" ",
    "up": b"\x1b[A",
    "down": b"\x1b[B",
    "right": b"\x1b[C",
    "left": b"\x1b[D",
}

REAL_CLAUDE_DIR = os.path.realpath(os.path.expanduser("~/.claude"))
REAL_CLAUDE_JSON = os.path.realpath(os.path.expanduser("~/.claude.json"))
REAL_NAKAMA_DIR = os.path.realpath(os.path.expanduser("~/.nakama"))
REAL_SUPPORT_DIR = os.path.realpath(os.path.expanduser("~/Library/Application Support/Claude"))
HOME = os.path.realpath(os.path.expanduser("~"))


# The copy that root runs. The user installs it with sudo, so no program running as the user can
# change the code root runs; tty-push refuses to run as root from anywhere else.
ROOT_COPY_DIR = "/usr/local/libexec/nakama-rpl6"
ROOT_COPY = ROOT_COPY_DIR + "/rpl6probe.py"
# Interpreters for the sudo line, best first. /usr/bin/python3 is a stub that runs Xcode's or the
# Command Line Tools' Python; Xcode's sits under /Applications, which the admin group can write.
ROOT_PYTHONS = ["/Library/Developer/CommandLineTools/usr/bin/python3", "/usr/bin/python3"]


def default_root():
    return os.path.realpath(os.path.expanduser(os.environ.get("RPL6_PROBE_ROOT", "~/nakama-rpl6-probe")))


def chain_problem(path):
    """None when the file and every folder above it are owned by root and not writable by group or
    others, so that only root can change it; else why not."""
    cur = os.path.realpath(path)
    while True:
        try:
            st = os.lstat(cur)
        except OSError as err:
            return "%s: %s" % (cur, os.strerror(err.errno))
        if st.st_uid != 0:
            return "%s is not owned by root" % cur
        if st.st_mode & 0o022:
            return "%s is writable by its group or by others" % cur
        if cur == os.sep:
            return None
        cur = os.path.dirname(cur)


def root_code_problem(script=None):
    """Why this process must not run as root: its script, interpreter or standard library could be
    changed by a program running as the user. None when all three are root's alone."""
    for path in (script or __file__, sys.executable, os.path.dirname(os.__file__)):
        problem = chain_problem(path)
        if problem:
            return problem
    return None


def root_python():
    """(interpreter, None) for the sudo line: the first whose real Python is root's alone."""
    why = "no Python found"
    for candidate in ROOT_PYTHONS:
        if not os.path.exists(candidate):
            continue
        try:
            out = subprocess.run([candidate, "-I", "-c", "import os, sys; print(sys.executable); print(os.__file__)"],
                                 capture_output=True, text=True, timeout=20)
        except (OSError, subprocess.SubprocessError) as err:
            why = "%s: %s" % (candidate, err)
            continue
        lines = out.stdout.split("\n")
        if out.returncode != 0 or len(lines) < 2:
            why = "%s did not run" % candidate
            continue
        why = chain_problem(lines[0]) or chain_problem(os.path.dirname(lines[1]))
        if not why:
            return candidate, None
        why = "%s runs %s, and %s" % (candidate, os.path.realpath(lines[0]), why)
    return None, why


def file_hash(path):
    try:
        with open(path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()
    except OSError:
        return None


def root_copy_problem():
    """None when the root-owned copy is installed, root's alone, and the same as this kit."""
    if not os.path.exists(ROOT_COPY):
        return "the root-owned copy %s is not installed" % ROOT_COPY
    problem = chain_problem(ROOT_COPY)
    if problem:
        return "the root-owned copy is not root's alone: %s" % problem
    if file_hash(ROOT_COPY) != file_hash(os.path.realpath(__file__)):
        return "%s differs from this kit" % ROOT_COPY
    return None


def install_lines():
    source = shlex.quote(os.path.realpath(__file__))
    return ["sudo install -d -o root -g wheel -m 0755 %s" % ROOT_COPY_DIR,
            "sudo install -o root -g wheel -m 0755 %s %s" % (source, ROOT_COPY)]


def hook_root():
    return os.path.dirname(os.path.dirname(os.path.realpath(__file__)))


class Paths:
    def __init__(self, root):
        self.root = root
        self.bin = os.path.join(root, "bin")
        self.script = os.path.join(self.bin, "rpl6probe.py")
        self.config = os.path.join(root, "config")
        self.play_cli = os.path.join(root, "play-cli")
        self.profile = os.path.join(root, "desktop-profile")
        self.capture = os.path.join(root, "capture")
        self.records = os.path.join(self.capture, "records")
        self.plans = os.path.join(self.capture, "plans")
        self.log = os.path.join(self.capture, "events.log")
        self.pushed = os.path.join(self.capture, "pushed.jsonl")
        self.notes = os.path.join(self.capture, "notes.jsonl")
        self.transcripts = os.path.join(self.capture, "transcripts")
        self.closed = os.path.join(self.capture, ".closed")


def root_problem(root, home=None):
    home = home or HOME
    if not os.path.basename(root).startswith("nakama-rpl6-probe") or os.path.dirname(root) in ("", os.sep):
        return "%s is not a throwaway folder named nakama-rpl6-probe…" % root
    for real in (REAL_CLAUDE_DIR, REAL_NAKAMA_DIR, REAL_SUPPORT_DIR):
        if root == real or root.startswith(real + os.sep) or real.startswith(root + os.sep):
            return "%s overlaps %s" % (root, real)
    if root in (REAL_CLAUDE_JSON, home):
        return "%s is not a throwaway folder" % root
    return None


def check_root(root):
    problem = root_problem(root)
    if problem:
        die("refusing: " + problem)


def die(message, code=2):
    print(message, file=sys.stderr)
    sys.exit(code)


def now():
    return time.time()


def clock(t):
    return datetime.datetime.fromtimestamp(t).strftime("%m-%d %H:%M:%S.%f")[:-3]


def write_private(path, data, exclusive=False):
    flags = os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | (os.O_EXCL if exclusive else os.O_TRUNC)
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(data)


def write_json_atomic(path, value):
    tmp = "%s.%d.tmp" % (path, os.getpid())
    write_private(tmp, (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode())
    os.replace(tmp, path)


def read_json(path, default=None):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    except OSError:
        return default
    try:
        with os.fdopen(fd, "rb") as f:
            return json.loads(f.read().decode("utf-8"))
    except (OSError, ValueError):
        return default


def read_private_json(path, uid):
    """(value, None) or (None, why): a regular file owned by `uid` and private to it, checked on the
    open file itself (no symlink, no swap between the check and the read)."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    except OSError as err:
        return None, os.strerror(err.errno)
    with os.fdopen(fd, "rb") as f:
        st = os.fstat(f.fileno())
        if not stat.S_ISREG(st.st_mode) or st.st_uid != uid or st.st_mode & 0o077:
            return None, "not a private file of yours"
        try:
            return json.loads(f.read(65536).decode("utf-8")), None
        except (OSError, ValueError):
            return None, "unreadable"


def append_line(path, line):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "a", encoding="utf-8") as f:
        f.write(line.rstrip("\n") + "\n")


def log_event(p, t, who, text):
    append_line(p.log, "%s  %-20s %s" % (clock(t), who, text))


def launcher(entrypoint):
    return {"cli": "cli", "claude-desktop": "desktop"}.get(entrypoint or "", entrypoint or "?")


def short(text, n):
    text = " ".join(str(text).split())
    return text[:n] + ("…" if len(text) > n else "")


def option(args, name, default=None):
    if name in args:
        i = args.index(name)
        if i + 1 < len(args):
            value = args[i + 1]
            del args[i : i + 2]
            return value
        die("%s needs a value" % name)
    return default


def flag(args, name):
    if name in args:
        args.remove(name)
        return True
    return False


# ----------------------------------------------------------------------------------------------
# The hook


def hook_summary(event, payload):
    parts = []
    for key in ("source", "reason", "notification_type", "permission_mode"):
        if isinstance(payload.get(key), str):
            parts.append("%s=%s" % (key, payload[key]))
    if payload.get("tool_name"):
        text = payload["tool_name"]
        ti = payload.get("tool_input")
        if isinstance(ti, dict) and isinstance(ti.get("command"), str):
            text += " `%s`" % short(ti["command"], 60)
        if event == "PostToolUse" and payload["tool_name"] == QUESTION_TOOL:
            text += " answers=%s" % json.dumps(question_answers(payload), ensure_ascii=False)
        parts.insert(0, text)
    if event == "UserPromptSubmit" and isinstance(payload.get("prompt"), str):
        parts.insert(0, "prompt=%s" % json.dumps(short(payload["prompt"], 70), ensure_ascii=False))
    if event == "Notification" and isinstance(payload.get("message"), str):
        parts.append("message=%s" % json.dumps(short(payload["message"], 70), ensure_ascii=False))
    return " ".join(parts)


def question_answers(payload):
    """The labels an AskUserQuestion was answered with, from PostToolUse (tool_input.answers or
    tool_response.answers: {question text: label})."""
    for holder in (payload.get("tool_response"), payload.get("tool_input")):
        if isinstance(holder, dict) and isinstance(holder.get("answers"), dict):
            return sorted(str(v) for v in holder["answers"].values())
    return []


def run_hook(event):
    p = Paths(hook_root())
    data = b""
    try:
        data = sys.stdin.buffer.read()
    except OSError:
        pass
    if not os.path.isdir(p.records) or os.path.exists(p.closed):
        if event == "PermissionRequest":
            sys.stdout.write("{}")
        return
    t0 = now()
    try:
        payload = json.loads(data.decode("utf-8")) if data else {}
    except ValueError:
        payload = {}
    payload = payload if isinstance(payload, dict) else {}
    base = os.path.join(p.records, "%d-%d-%s" % (int(t0 * 1e6), os.getpid(), event))
    record = {
        "hook": event,
        "start": t0,
        "pid": os.getpid(),
        "env_names": sorted(k for k in os.environ if k.startswith("CLAUDE")),
        "env": {k: os.environ[k] for k in ENV_VALUES if k in os.environ},
        "stdin_file": os.path.basename(base) + ".stdin",
    }
    who = "%s %s" % (launcher(os.environ.get("CLAUDE_CODE_ENTRYPOINT")), (payload.get("session_id") or "?")[:8])
    try:
        write_private(base + ".stdin", data, exclusive=True)
        write_json_atomic(base + ".json", record)
        log_event(p, t0, who, "%s %s" % (event, hook_summary(event, payload)))
    except OSError:
        pass
    if event == "PermissionRequest":
        sys.stdout.write("{}")  # no decision: the session shows its own prompt
        sys.stdout.flush()


# ----------------------------------------------------------------------------------------------
# Setup


def hook_command(p, event):
    script = shlex.quote(p.script)
    neutral = "printf '{}'; " if event == "PermissionRequest" else ""
    return "[ -f %s ] || { %sexit 0; }; exec /usr/bin/python3 -I %s hook %s" % (script, neutral, script, event)


def hooks_config(p):
    return {e: [{"hooks": [{"type": "command", "command": hook_command(p, e), "timeout": HOOK_TIMEOUT}]}] for e in HOOK_EVENTS}


def claude_version():
    claude = shutil.which("claude")
    if not claude:
        return None
    try:
        out = subprocess.run([claude, "--version"], capture_output=True, text=True, timeout=20)
        found = re.search(r"\d+\.\d+\.\d+", out.stdout or "")
        return found.group(0) if found else None
    except (OSError, subprocess.SubprocessError):
        return None


def desktop_version():
    try:
        out = subprocess.run(
            ["/usr/bin/defaults", "read", os.path.join(DESKTOP_APP, "Contents", "Info.plist"), "CFBundleShortVersionString"],
            capture_output=True, text=True, timeout=10,
        )
        return out.stdout.strip() or None
    except (OSError, subprocess.SubprocessError):
        return None


def cmd_setup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.exists("/usr/bin/python3"):
        die("/usr/bin/python3 is missing: install the Xcode Command Line Tools first")
    for d in (p.root, p.bin, p.config, p.play_cli, p.capture, p.records, p.plans):
        os.makedirs(d, exist_ok=True)
    for d in (p.root, p.bin, p.capture, p.records, p.plans, p.config):
        os.chmod(d, 0o700)
    if os.path.exists(p.closed):
        os.remove(p.closed)
        print("reopened the capture after a cleanup: run `rpl6 cleanup` again when done")
    shutil.copyfile(os.path.realpath(__file__), p.script)
    os.chmod(p.script, 0o700)
    settings = {"permissions": PERMISSIONS, "hooks": hooks_config(p)}
    write_json_atomic(os.path.join(p.config, "settings.json"), settings)
    print("terminal sessions: CLAUDE_CONFIG_DIR=%s, %d hooks, default mode, touch, sleep and ping allowed" % (p.config, len(HOOK_EVENTS)))
    info = read_json(os.path.join(p.capture, "setup.json"), {})
    info.setdefault("created", now())
    info["claude_version"] = claude_version()
    info["desktop_version"] = desktop_version()
    info["macos"] = subprocess.run(["/usr/bin/sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip()
    write_json_atomic(os.path.join(p.capture, "setup.json"), info)
    append_line(p.log, "%s  setup done" % clock(now()))
    print("Claude Code: %s; Claude Desktop: %s; macOS %s" % (info["claude_version"] or "not on PATH", info["desktop_version"] or "?", info["macos"]))
    problem = root_copy_problem()
    if problem:
        print("root-owned copy: %s. The sudo step runs only that copy. Read the script, then type:" % problem)
        for line in install_lines():
            print("  " + line)
        print("  (sha256 of this kit: %s)" % file_hash(os.path.realpath(__file__)))
    else:
        print("root-owned copy: %s, the same as this kit" % ROOT_COPY)
    python, why = root_python()
    print("Python for the sudo step: %s" % (python or "NONE: %s" % why))
    print("next: run `~/nakama-rpl6-probe/bin/rpl6probe.py watch` in its own tab")


def require_setup(p):
    if not os.path.isdir(p.records):
        die("not set up: run `rpl6 setup` first")
    if os.path.exists(p.closed):
        die("cleanup already ran: the capture is closed")


# ----------------------------------------------------------------------------------------------
# The keychain: the isolated login must never land in, or be signed out of, your normal item
# (the RPL-P5 kit's rules, unchanged)

KEYCHAIN_SERVICE = "Claude Code-credentials"
MIN_ISOLATED_LOGIN = (2, 1, 332)


def keychain_items():
    """Names of Claude Code's keychain items and the default item's modification date, read with
    `security dump-keychain` without -d: attributes only, never a secret."""
    try:
        out = subprocess.run(["/usr/bin/security", "dump-keychain"], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError):
        return None
    items = {}
    for block in out.stdout.split("keychain: ")[1:]:
        svce = re.search(r'"svce"<blob>="([^"]*)"', block)
        if not svce or not svce.group(1).startswith(KEYCHAIN_SERVICE):
            continue
        mdat = re.search(r'"mdat"<timedate>=[^"]*"([0-9]+Z)', block)
        items[svce.group(1)] = mdat.group(1) if mdat else None
    return items


def keychain_snapshot(p):
    path = os.path.join(p.capture, "keychain.json")
    if os.path.exists(path):
        return
    items = keychain_items()
    if items is None:
        die("could not read the keychain's item names (security dump-keychain); not starting a sign-in")
    write_json_atomic(path, {"t": now(), "items": items})


def expected_keychain_item(p):
    return "%s-%s" % (KEYCHAIN_SERVICE, hashlib.sha256(p.config.encode()).hexdigest()[:8])


def keychain_status(p):
    snap = read_json(os.path.join(p.capture, "keychain.json"))
    if not snap:
        return None, "none", "no keychain snapshot (no `rpl6 cli` run yet)"
    now_items = keychain_items()
    if now_items is None:
        return None, "unsure", "could not read the keychain's item names"
    before = snap.get("items", {})
    new = sorted(n for n in now_items if n not in before and n != KEYCHAIN_SERVICE)
    default_note = ""
    if KEYCHAIN_SERVICE in before and before.get(KEYCHAIN_SERVICE) != now_items.get(KEYCHAIN_SERVICE):
        default_note = "; your default item was modified since (a normal token refresh does that too)"
    if len(new) == 1 and new[0] == expected_keychain_item(p):
        return new[0], "probe", "probe login in its own item, with the expected name%s" % default_note
    if len(new) == 1:
        return None, "unsure", "one new Claude Code item since the first `rpl6 cli`, but not with the name expected for the probe's folder: not touching it%s" % default_note
    if not new:
        return None, "none", "NO new Claude Code item since the first `rpl6 cli`: not signed in, already signed out, or the login went into your default item%s" % default_note
    return None, "unsure", "%d new Claude Code items since the first `rpl6 cli`: cannot tell which is the probe's" % len(new)


def version_tuple(text):
    return tuple(int(x) for x in re.findall(r"\d+", text or "")[:3]) or None


def cmd_cli(args):
    p = Paths(default_root())
    require_setup(p)
    claude = shutil.which("claude")
    if not claude:
        die("claude is not on PATH")
    version = version_tuple(claude_version())
    if not version or version < MIN_ISOLATED_LOGIN:
        die("Claude Code %s is older than %s, the first version known to keep a CLAUDE_CONFIG_DIR login in its own keychain item: not starting a sign-in that could replace your normal login" % (
            ".".join(map(str, version or ())) or "?", ".".join(map(str, MIN_ISOLATED_LOGIN))))
    keychain_snapshot(p)
    env = {k: v for k, v in os.environ.items() if not (k.startswith("CLAUDE") or k == "CLAUDECODE")}
    env["CLAUDE_CONFIG_DIR"] = p.config
    env["DISABLE_AUTOUPDATER"] = "1"
    argv = [claude]
    if "--bypass" in args:
        argv += ["--permission-mode", "bypassPermissions"]
    os.chdir(p.play_cli)
    print("starting Claude Code in %s with CLAUDE_CONFIG_DIR=%s%s" % (p.play_cli, p.config, " (bypass permissions)" if "--bypass" in args else ""))
    os.execve(claude, argv, env)


def cmd_watch(_args):
    p = Paths(default_root())
    require_setup(p)
    print("following %s (Ctrl+C to stop)" % p.log)
    pos = 0
    try:
        pos = max(0, os.path.getsize(p.log) - 4000)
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


def cmd_note(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) < 2:
        die('usage: note STEP "text"')
    t = now()
    append_line(p.notes, json.dumps({"t": t, "step": args[0], "text": " ".join(args[1:])}, ensure_ascii=False))
    log_event(p, t, "note", "%s: %s" % (args[0], " ".join(args[1:])))
    print("noted %s" % args[0])


# ----------------------------------------------------------------------------------------------
# Sessions and their state, from the hooks


def safe_name(text):
    return "".join(c if c.isalnum() or c in "-_." else "_" for c in text)


def load_records(p):
    records = []
    try:
        names = sorted(os.listdir(p.records))
    except OSError:
        return records
    for name in names:
        if not name.endswith(".json"):
            continue
        record = read_json(os.path.join(p.records, name))
        if not isinstance(record, dict):
            continue
        payload = {}
        if isinstance(record.get("stdin_file"), str) and "/" not in record["stdin_file"]:
            payload = read_json(os.path.join(p.records, record["stdin_file"]), {})
        record["_payload"] = payload if isinstance(payload, dict) else {}
        records.append(record)
    records.sort(key=lambda r: r.get("start", 0))
    return records


def sessions(p, records=None):
    by_id = {}
    for r in load_records(p) if records is None else records:
        payload = r["_payload"]
        env = r.get("env", {})
        sid = payload.get("session_id") or env.get("CLAUDE_CODE_SESSION_ID")
        if not sid or payload.get("agent_id"):
            continue
        s = by_id.setdefault(sid, {"session_id": sid, "first": r["start"]})
        s["last"] = r["start"]
        s["last_hook"] = r["hook"]
        if env.get("CLAUDE_CODE_ENTRYPOINT"):
            s["launcher"] = launcher(env["CLAUDE_CODE_ENTRYPOINT"])
        if env.get("CLAUDE_PID"):
            s["claude_pid"] = env["CLAUDE_PID"]
        if env.get("CLAUDE_CONFIG_DIR"):
            s["probe_config"] = os.path.realpath(env["CLAUDE_CONFIG_DIR"]) == os.path.realpath(p.config)
        for key in ("permission_mode", "cwd", "transcript_path"):
            if payload.get(key):
                s[key] = payload[key]
        if r["hook"] == "SessionStart":
            s["started"] = r["start"]
        if r["hook"] == "SessionEnd":
            s["ended"] = True
    # One process can report more than one session id: the VS Code terminal gave two SessionStarts
    # 2 s apart on one pid and tty, and only the second wrote a transcript (/clear does the same).
    # Only the newest session on a process is live; the older ones are never targets, even when the
    # newest has ended and an older one never got its SessionEnd.
    newest = {}
    for s in by_id.values():
        if s.get("claude_pid"):
            key = str(s["claude_pid"])
            if key not in newest or s.get("started", s["first"]) > newest[key].get("started", newest[key]["first"]):
                newest[key] = s
    for s in by_id.values():
        s["problem"] = None
        if s.get("ended"):
            s["problem"] = "the session ended"
        elif s.get("launcher") != "cli" or not s.get("probe_config"):
            s["problem"] = "not a terminal session of the probe's own config"
        elif os.path.realpath(str(s.get("cwd", ""))) != os.path.realpath(p.play_cli):
            s["problem"] = "not a session in the probe's play-cli folder"
        elif not s.get("claude_pid"):
            s["problem"] = "no CLAUDE_PID in its hooks"
        elif newest.get(str(s["claude_pid"])) is not s:
            s["problem"] = "superseded: a newer session started on the same process"
    return sorted(by_id.values(), key=lambda s: s["last"])


def session_state(records, sid):
    """('idle' | 'question' | 'busy', why) from the session's own hooks, whatever the screen shows.
    idle: the last hook was Stop (or SessionStart) with no permission or question reminder since.
    question: an AskUserQuestion is open (its PermissionRequest or PreToolUse is the last hook).
    busy: anything else, with the reason."""
    last = None
    notice = None
    for r in records:
        payload = r["_payload"]
        if payload.get("session_id") != sid or payload.get("agent_id"):
            continue
        if r["hook"] == "Notification":
            if payload.get("notification_type") in ("permission_prompt", "elicitation_dialog"):
                notice = payload.get("notification_type")
            continue
        last = r
        notice = None
    if last is None:
        return "busy", "no hooks seen for the session"
    hook, payload = last["hook"], last["_payload"]
    tool = payload.get("tool_name")
    if hook == "SessionEnd":
        return "busy", "the session ended"
    if hook in ("PermissionRequest", "PreToolUse") and tool == QUESTION_TOOL:
        return "question", "a question (AskUserQuestion) is open"
    if hook == "PermissionRequest":
        return "busy", "a permission request is open (%s)" % tool
    if hook not in ("Stop", "SessionStart"):
        return "busy", "a turn is running (last hook %s)" % hook
    if notice:
        return "busy", "a %s reminder came after the last Stop" % notice
    return "idle", "idle"


def cmd_idle(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 1:
        die("usage: idle SESSION_ID")
    state, why = session_state(load_records(p), args[0])
    print("%s: %s" % (state, why))
    sys.exit(0 if state == "idle" else 1)


# ----------------------------------------------------------------------------------------------
# Processes and terminals


def run_cmd(argv, **kw):
    """subprocess.run; under tty-push's sudo the child runs entirely as the user, never as root."""
    if _USER_IDS is None or os.getuid() != 0:
        return subprocess.run(argv, **kw)
    with as_root():
        return subprocess.run(argv, user=_USER_IDS[0], group=_USER_IDS[1], extra_groups=[], **kw)


def run_ps(fields, pid):
    try:
        out = run_cmd(["/bin/ps", "-o", fields, "-p", str(int(pid))], capture_output=True, text=True, timeout=10)
    except (OSError, subprocess.SubprocessError, ValueError):
        return None
    return out.stdout.strip() or None


def proc_info(pid):
    """uid, pgid, tpgid (the terminal's foreground group), stat, tty and command name of a
    process, from ps; None when it is gone."""
    line = run_ps("uid=,pgid=,tpgid=,ppid=,stat=,tty=,comm=", pid)
    if not line:
        return None
    parts = line.split(None, 6)
    if len(parts) < 7:
        return None
    return {
        "uid": int(parts[0]), "pgid": int(parts[1]), "tpgid": int(parts[2]), "ppid": int(parts[3]),
        "stat": parts[4], "tty": parts[5], "comm": parts[6],
    }


def proc_env(pid):
    """The environment a process was started with (KERN_PROCARGS2). Own processes, or any as
    root. None when unreadable."""
    libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)
    mib = (ctypes.c_int * 3)(1, 49, int(pid))  # CTL_KERN, KERN_PROCARGS2
    size = ctypes.c_size_t(0)
    if libc.sysctl(mib, 3, None, ctypes.byref(size), None, 0) != 0 or size.value <= 4:
        return None
    buf = ctypes.create_string_buffer(size.value)
    if libc.sysctl(mib, 3, buf, ctypes.byref(size), None, 0) != 0:
        return None
    return parse_procargs(buf.raw[: size.value])


def parse_procargs(data):
    argc = struct.unpack("<i", data[:4])[0]
    rest = data[4:]
    end = rest.find(b"\0")
    rest = rest[end:].lstrip(b"\0")  # the exec path, then padding
    parts = rest.split(b"\0")
    env = {}
    for raw in parts[argc:]:
        if not raw:
            break
        key, sep, value = raw.decode("utf-8", "replace").partition("=")
        if sep:
            env[key] = value
    return env


TTY_RE = re.compile(r"^ttys[0-9]{3,4}$")


def tty_device(name):
    return "/dev/" + name if TTY_RE.match(name or "") else None


def terminal_app(pid):
    """The app the terminal runs in: walks up the parent chain (names only)."""
    names = []
    seen = 0
    while pid and int(pid) > 1 and seen < 12:
        info = proc_info(pid)
        if not info:
            break
        names.append(info["comm"])
        pid = info["ppid"]
        seen += 1
    joined = " ".join(names)
    for marker, label in (("Terminal.app", "Terminal"), ("iTerm", "iTerm2"), ("Visual Studio Code", "VS Code"), ("Code Helper", "VS Code"),
                          ("Cursor", "Cursor"), ("Warp", "Warp"), ("ghostty", "Ghostty"), ("tmux", "tmux")):
        if marker in joined:
            return label
    return os.path.basename(names[-1]) if names else "?"


def own_tty():
    for fd in (0, 1, 2):
        try:
            return os.path.basename(os.ttyname(fd))
        except OSError:
            continue
    return None


def is_claude_executable(path):
    """The native Claude Code binary, as ps names it: a file named claude (the launcher link, or
    Desktop's bundled CLI), or a version file of the native install, .../claude/versions/2.1.332.
    npm's node-based install is not accepted."""
    return os.path.basename(path) == "claude" or re.search(r"/claude/versions/[0-9]+(\.[0-9]+)+$", path) is not None


def process_problem(p, s, uid, info=None, env=None):
    """None when the session's claude process can safely receive typed bytes; else why not.
    `info` and `env` are passed by the self-test."""
    pid = s.get("claude_pid")
    info = info if info is not None else proc_info(pid)
    if not info:
        return "the session's process (pid %s) is gone" % pid
    if info["uid"] != uid:
        return "the session's process belongs to another user"
    if not is_claude_executable(info["comm"]):
        return "pid %s is not claude (%s)" % (pid, os.path.basename(info["comm"]))
    if not tty_device(info["tty"]):
        return "the session's process has no terminal (%s)" % info["tty"]
    if "T" in info["stat"]:
        return "claude is stopped (%s): typed text would wait in %s" % (info["stat"], info["tty"])
    if info["tpgid"] != info["pgid"] or "+" not in info["stat"]:
        return "claude is not in the foreground of %s (suspended, or a program runs in front of it): the shell would get the text" % info["tty"]
    env = env if env is not None else proc_env(pid)
    if env is None:
        return "cannot read the session process's environment"
    if os.path.realpath(env.get("CLAUDE_CONFIG_DIR", "")) != os.path.realpath(p.config):
        return "the session's process does not run with the probe's CLAUDE_CONFIG_DIR"
    return None


def cmd_sessions(_args):
    p = Paths(default_root())
    require_setup(p)
    records = load_records(p)
    rows = sessions(p, records)
    if not rows:
        print("no sessions seen yet")
    if any(s.get("launcher") == "cli" for s in rows):
        print("keychain: %s" % keychain_status(p)[2])
    for s in rows:
        state, why = session_state(records, s["session_id"])
        info = proc_info(s.get("claude_pid")) if s.get("claude_pid") and not s.get("ended") else None
        where = "pid %s %s in %s, %s" % (s.get("claude_pid"), info["tty"], terminal_app(s["claude_pid"]),
                                         "foreground" if info["tpgid"] == info["pgid"] else "NOT foreground") if info else "no process"
        print("%s  %-8s %-18s last %s (%s)  %s  state %s  %s" % (
            s["session_id"], s.get("launcher", "?"), s.get("permission_mode", "mode ?"), clock(s["last"]), s.get("last_hook"),
            where, why, "target ok" if not s["problem"] else "not a target: " + s["problem"]))


# ----------------------------------------------------------------------------------------------
# Route 1: Claude Desktop and the debugging pipe


def asar_files(path, wanted):
    """Read named files out of an Electron app.asar, read-only. Returns {name: bytes}."""
    found = {}
    with open(path, "rb") as f:
        _, header_size = struct.unpack("<II", f.read(8))
        header = f.read(header_size)
        _, json_len = struct.unpack("<II", header[:8])
        tree = json.loads(header[8 : 8 + json_len])
        base = 8 + header_size
        for name in wanted:
            node = tree
            for part in name.split("/"):
                node = (node.get("files") or {}).get(part) if isinstance(node, dict) else None
                if node is None:
                    break
            if not isinstance(node, dict) or "offset" not in node or node.get("unpacked"):
                continue
            f.seek(base + int(node["offset"]))
            found[name] = f.read(int(node["size"]))
    return found


def asar_findings(main_js):
    """What the start-up script says about debugging switches, as short facts."""
    text = main_js.decode("utf-8", "replace")
    facts = {}
    facts["refuses"] = "refusing to start" in text and "a debugging or network-override switch is present" in text
    found = re.search(r'\[("remote-debugging-port"(?:,"[a-z0-9-]+")+)\]', text)
    facts["switches"] = json.loads("[%s]" % found.group(1)) if found else []
    facts["signed_test_token"] = "CLAUDE_CDP_AUTH" in text and "ed25519" in text
    facts["user_data_dir_env_dropped"] = "delete e.CLAUDE_USER_DATA_DIR" in text
    facts["relocated_profile_turns_pairing_off"] = "localPairingDisabledReason" in text and "userData relocated" in text
    facts["knows_user_data_dir_switch"] = 'hasSwitch("user-data-dir")' in text
    return facts


def cmd_asar_check(_args):
    asar = os.path.join(DESKTOP_APP, "Contents", "Resources", "app.asar")
    version = desktop_version()
    print("Claude Desktop %s (analysed: %s)" % (version or "?", DESKTOP_ANALYSED))
    try:
        files = asar_files(asar, ["package.json", ".vite/build/index.pre.js"])
    except (OSError, ValueError, struct.error) as err:
        die("cannot read %s: %s" % (asar, err), 1)
    main = (json.loads(files.get("package.json", b"{}")) or {}).get("main")
    print("entry point: %s, which loads .vite/build/index.pre.js" % main)
    facts = asar_findings(files.get(".vite/build/index.pre.js", b""))
    print("refuses to start with a debugging or network-override switch: %s" % ("YES" if facts["refuses"] else "not found"))
    print("switches it checks (argv and the command line): %s" % (", ".join(facts["switches"]) or "?"))
    print("exception: a short-lived token signed with Anthropic's Ed25519 key (CLAUDE_CDP_AUTH): %s" % ("present" if facts["signed_test_token"] else "not found"))
    print("CLAUDE_USER_DATA_DIR dropped from the environment in packaged builds: %s" % facts["user_data_dir_env_dropped"])
    print("a relocated profile (--user-data-dir) turns local pairing off for that launch: %s" % facts["relocated_profile_turns_pairing_off"])
    print("knows the --user-data-dir switch: %s" % facts["knows_user_data_dir_switch"])
    print("RESULT asar-check version=%s refuses=%s switches=%d token-exception=%s" % (
        version, facts["refuses"], len(facts["switches"]), facts["signed_test_token"]))


def high_fd(fd):
    """Move fd to a number above 9, close-on-exec, so posix_spawn's dup2 to 3 and 4 is real."""
    new = fcntl.fcntl(fd, fcntl.F_DUPFD_CLOEXEC, 10)
    os.close(fd)
    return new


def cmd_desktop_pipe_check(args):
    """Start a separate Claude Desktop with its own profile and --remote-debugging-pipe, holding the
    pipe (fds 3 and 4) here. Expected: it prints "refusing to start" and exits 1 before it opens a
    window or takes a lock. It never quits, relaunches or talks to your running Desktop."""
    p = Paths(default_root())
    require_setup(p)
    binary = os.path.join(DESKTOP_APP, "Contents", "MacOS", "Claude")
    if not os.access(binary, os.X_OK):
        die("no %s" % binary)
    version = desktop_version()
    if version != DESKTOP_ANALYSED and "--any-version" not in args:
        die("Claude Desktop is %s, not %s, the version Phase 0 read: run `rpl6 asar-check` first, then add --any-version" % (version, DESKTOP_ANALYSED))
    os.makedirs(p.profile, mode=0o700, exist_ok=True)
    to_child_r, to_child_w = (high_fd(fd) for fd in os.pipe())
    from_child_r, from_child_w = (high_fd(fd) for fd in os.pipe())
    err_path = os.path.join(p.capture, "desktop-pipe-stderr.txt")
    err_fd = os.open(err_path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_NOFOLLOW, 0o600)
    env = {k: v for k, v in os.environ.items() if not (k.startswith(("CLAUDE", "ELECTRON")) or k in ("CLAUDECODE", "NODE_OPTIONS"))}
    argv = [binary, "--user-data-dir=" + p.profile, "--remote-debugging-pipe"]
    actions = [
        (os.POSIX_SPAWN_OPEN, 0, "/dev/null", os.O_RDONLY, 0),
        (os.POSIX_SPAWN_DUP2, err_fd, 1),
        (os.POSIX_SPAWN_DUP2, err_fd, 2),
        (os.POSIX_SPAWN_DUP2, to_child_r, 3),
        (os.POSIX_SPAWN_DUP2, from_child_w, 4),
    ]
    t0 = now()
    log_event(p, t0, "desktop", "pipe-check: starting a separate Desktop with its own profile and --remote-debugging-pipe")
    pid = os.posix_spawn(binary, argv, env, file_actions=actions)
    for fd in (to_child_r, from_child_w, err_fd):
        os.close(fd)
    print("started a separate Desktop, pid %d, profile %s; waiting up to 15 s" % (pid, p.profile))

    def wait_exit(seconds):
        end = now() + seconds
        while now() < end:
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                return os.waitstatus_to_exitcode(status) if hasattr(os, "waitstatus_to_exitcode") else status >> 8
            time.sleep(0.1)
        return None

    code = wait_exit(15)
    started = code is None
    reply = None
    exited_on_close = None
    if started:
        # Not expected. One harmless call, logged by name only, to see whether the pipe is live.
        log_event(p, now(), "desktop", "pipe-check: still running after 15 s; CDP Browser.getVersion")
        try:
            os.write(to_child_w, json.dumps({"id": 1, "method": "Browser.getVersion"}).encode() + b"\0")
            data = b""
            end = now() + 5
            while now() < end and b"\0" not in data:
                if select.select([from_child_r], [], [], 0.2)[0]:
                    chunk = os.read(from_child_r, 65536)
                    if not chunk:
                        break
                    data += chunk
            reply = "answered" if data else "no answer"
        except OSError as err:
            reply = "pipe error %s" % err.errno
    os.close(to_child_w)
    os.close(from_child_r)
    if started:
        code = wait_exit(10)
        exited_on_close = code is not None
        if code is None:
            os.kill(pid, signal.SIGTERM)
            code = wait_exit(5)
            if code is None:
                os.kill(pid, signal.SIGKILL)
                code = wait_exit(5)
    with open(err_path, encoding="utf-8", errors="replace") as f:
        lines = f.read().splitlines()
    own = [ln for ln in lines if ln.startswith("Claude:")]
    for ln in own:
        print("stderr: %s" % ln)
    print("other stderr lines (not shown, kept in capture/): %d" % (len(lines) - len(own)))
    refused = any("refusing to start" in ln for ln in own)
    result = "RESULT desktop-pipe-check refused=%s exit=%s started=%s cdp=%s exited-on-pipe-close=%s ms=%d" % (
        refused, code, started, reply or "not tried", exited_on_close if started else "n/a", (now() - t0) * 1000)
    print(result)
    log_event(p, now(), "desktop", result)
    if started:
        print("Desktop started with the pipe: NOT what Phase 0 read. Stop here and tell the coordinator.")


# ----------------------------------------------------------------------------------------------
# Route 2: TIOCSTI


def tiocsti(fd, data):
    """Push bytes one by one. An OSError carries .call and .pushed, the bytes that went in."""
    for i, byte in enumerate(data):
        try:
            fcntl.ioctl(fd, termios.TIOCSTI, bytes([byte]))
        except OSError as err:
            err.call, err.pushed = "TIOCSTI", i
            raise


def queued(fd):
    """Bytes waiting in a terminal's input queue."""
    try:
        buf = fcntl.ioctl(fd, termios.FIONREAD, b"\0\0\0\0")
    except OSError as err:
        err.call, err.pushed = "FIONREAD", 0
        raise
    return struct.unpack("i", buf)[0]


def os_error_text(err):
    if getattr(err, "call", None) == "TIOCSTI":
        return "TIOCSTI refused by macOS: errno %d (%s)" % (err.errno, os.strerror(err.errno))
    return "%s failed: errno %s (%s)" % (getattr(err, "call", "a terminal call"), err.errno, os.strerror(err.errno or 0))


_USER_IDS = None


@contextlib.contextmanager
def as_root():
    """Root for the TIOCSTI ioctl only; tty-push runs as the user otherwise (see become_user)."""
    if _USER_IDS is None or os.getuid() != 0:
        yield
        return
    os.seteuid(0)
    try:
        yield
    finally:
        os.seteuid(_USER_IDS[0])


def become_user(uid, gid):
    """Under sudo: act as the user (effective ids) for everything but TIOCSTI, so root never
    reads or writes a file of the probe folder and never runs a command."""
    global _USER_IDS
    os.setgroups([gid])
    os.setegid(gid)
    os.seteuid(uid)
    _USER_IDS = (uid, gid)


def cmd_tiocsti_self(_args):
    """Step 1: does macOS still support TIOCSTI? Two throwaway pseudo-terminals of this command's
    own: one as the child's controlling terminal (expected: ok), one not (expected: refused)."""
    results = {}
    for label, own in (("own controlling terminal", True), ("another terminal", False)):
        master, slave = pty.openpty()
        master2, slave2 = pty.openpty()
        name, other = os.ttyname(slave), os.ttyname(slave2)
        r, w = os.pipe()
        pid = os.fork()
        if pid == 0:
            res = "?"
            try:
                os.close(r)
                os.setsid()
                fd = os.open(name, os.O_RDWR)  # becomes the controlling terminal
                target = fd if own else os.open(other, os.O_RDWR | os.O_NOCTTY)
                try:
                    tiocsti(target, b"ok\n")
                    res = "pushed"
                except OSError as err:
                    res = "refused errno %d (%s)" % (err.errno, os.strerror(err.errno))
            except BaseException as err:  # the child must never return into the caller
                res = "child error %s" % type(err).__name__
            finally:
                os.write(w, res.encode())
                os._exit(0)
        os.close(w)
        res = os.read(r, 200).decode()
        os.close(r)
        target = slave if own else slave2
        got = b""
        for _ in range(30):
            if select.select([target], [], [], 0.1)[0]:
                got += os.read(target, 100)
            for m in (master, master2):
                if select.select([m], [], [], 0)[0]:
                    os.read(m, 100)  # drain the echo, or the child's exit waits on it
            if os.waitpid(pid, os.WNOHANG)[0]:
                break
        for fd in (master, slave, master2, slave2):
            os.close(fd)
        results[label] = (res, got)
        print("%s: %s; the terminal read %r" % (label, res, got))
    ok = results["own controlling terminal"][1] == b"ok\n" and results["another terminal"][1] == b""
    print("RESULT tiocsti-self own=%s other=%s as-expected=%s macos=%s" % (
        results["own controlling terminal"][0].split()[0], results["another terminal"][0].split()[0], ok,
        subprocess.run(["/usr/bin/sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip()))


def text_problem(text, multiline):
    if not text:
        return "empty text"
    if len(text.encode("utf-8")) > MAX_TEXT:
        return "longer than %d bytes" % MAX_TEXT
    for c in text:
        if c == "\n" and multiline:
            continue
        if ord(c) < 0x20 or ord(c) == 0x7F or 0x80 <= ord(c) < 0xA0:
            return "control character %r (only --paste may hold line breaks; no escape sequences)" % c
    return None


def encode_text(text):
    problem = text_problem(text, False)
    if problem:
        raise ValueError(problem)
    return text.encode("utf-8"), b"\r", text


def encode_paste(text):
    """Bracketed paste, as a terminal sends one: line breaks stay in one prompt."""
    text = text.replace("\\n", "\n")
    problem = text_problem(text, True)
    if problem:
        raise ValueError(problem)
    return PASTE_START + text.replace("\n", "\r").encode("utf-8") + PASTE_END, b"\r", text


def encode_keys(spec):
    """Comma-separated: a key name (enter, tab, esc, space, up, down, left, right), one digit or
    letter, or text:WORDS. Sent as is, nothing added: end with enter if the answer needs it."""
    out = b""
    for token in [t.strip() for t in spec.split(",") if t.strip()]:
        if token in KEYS:
            out += KEYS[token]
        elif re.match(r"^[0-9a-zA-Z]$", token):
            out += token.encode()
        elif token.startswith("text:"):
            problem = text_problem(token[5:], False)
            if problem:
                raise ValueError(problem)
            out += token[5:].encode("utf-8")
        else:
            raise ValueError("unknown key %r" % token)
    if not out:
        raise ValueError("no keys")
    if len(out) > 64:
        raise ValueError("more than 64 key bytes")
    return out, b"", None


def gate(p, s, expect, uid, records=None):
    """Every reason not to type into this session now, as one string, or None."""
    if s.get("problem"):
        return "not a probe target: " + s["problem"]
    records = load_records(p) if records is None else records
    state, why = session_state(records, s["session_id"])
    if state != expect:
        return "hooks: %s (this push needs %s)" % (why, expect)
    return process_problem(p, s, uid)


def find_target(p, target, records):
    rows = [s for s in sessions(p, records) if s.get("launcher") == "cli" and s.get("probe_config") and not s.get("ended")]
    if target == "cli":
        rows = [s for s in rows if not str(s["problem"]).startswith("superseded")]
    else:
        rows = [s for s in rows if s["session_id"].startswith(target)]
    if not rows:
        return None, "no live terminal probe session matches %r (sessions outside the probe's config and folder are never targets)" % target
    if len(rows) > 1:
        return None, "%d live terminal probe sessions match; name one by id prefix:\n%s" % (len(rows), "\n".join("  " + s["session_id"][:8] for s in rows))
    return rows[0], None


def cmd_tty_plan(args):
    p = Paths(default_root())
    require_setup(p)
    args = list(args)
    case = option(args, "--case")
    expect = option(args, "--expect", "idle")
    text, paste, keys = option(args, "--text"), option(args, "--paste"), option(args, "--keys")
    if not case or not re.match(r"^[A-Za-z0-9-]{1,20}$", case) or len(args) != 1 or expect not in ("idle", "question") \
            or sum(x is not None for x in (text, paste, keys)) != 1:
        die('usage: tty-plan {cli,SESSION_ID_PREFIX} (--text "yes" | --paste "line one\\nline two" | --keys 2,enter) --case LABEL [--expect idle|question]')
    if keys is not None and expect != "question":
        die("--keys is for answering an open AskUserQuestion: add --expect question")
    if keys is None and expect == "question":
        die("--expect question takes --keys")
    try:
        body, enter, expected = encode_keys(keys) if keys is not None else encode_paste(paste) if paste is not None else encode_text(text)
    except ValueError as err:
        die("refused: %s" % err, 1)
    records = load_records(p)
    s, problem = find_target(p, args[0], records)
    if problem:
        log_event(p, now(), "cli -", "PLAN %s refused: %s" % (case, problem.split("\n")[0]))
        die("refused: " + problem, 1)
    problem = gate(p, s, expect, os.getuid(), records)
    info = proc_info(s["claude_pid"])
    if not problem and info and info["tty"] == own_tty():
        problem = "the target is this terminal: run Control in another tab"
    if problem:
        log_event(p, now(), "cli %s" % s["session_id"][:8], "PLAN %s refused: %s" % (case, problem))
        die("refused: %s" % problem, 1)
    root_side = root_copy_problem()
    if root_side:
        die("refused: %s. Install it first, typing these yourself:\n  %s" % (root_side, "\n  ".join(install_lines())), 1)
    plan_id = "%s-%s" % (case.lower(), uuid.uuid4().hex[:8])
    line, why = sudo_line(plan_id)
    if why:
        die("refused: %s" % why, 1)
    plan = {
        "id": plan_id, "created": now(), "case": case, "expect": expect, "session_id": s["session_id"],
        "claude_pid": s["claude_pid"], "tty": info["tty"], "terminal": terminal_app(s["claude_pid"]),
        "body": body.hex(), "enter": enter.hex(), "expected_prompt": expected,
        "kind": "keys" if keys is not None else "paste" if paste is not None else "text",
        "display": keys if keys is not None else (paste if paste is not None else text),
    }
    write_json_atomic(os.path.join(p.plans, plan_id + ".json"), plan)
    log_event(p, now(), "cli %s" % s["session_id"][:8], "PLAN %s %s %s on %s in %s (valid %d s)" % (
        case, plan["kind"], json.dumps(plan["display"], ensure_ascii=False), info["tty"], plan["terminal"], PLAN_TTL))
    print("plan %s: %s %s into session %s, pid %s, %s in %s. Gates passed: %s, claude in the foreground." % (
        plan_id, plan["kind"], json.dumps(plan["display"], ensure_ascii=False), s["session_id"][:8], s["claude_pid"], info["tty"],
        plan["terminal"], expect))
    if keys is not None:
        label = question_label(records, s["session_id"], keys)
        print("the key picks %s" % (json.dumps(label, ensure_ascii=False) if label else "an option this kit cannot name: the answer will be unchecked"))
    print("valid %d s, once. Run it yourself:" % PLAN_TTL)
    print("  " + line)


def frontmost():
    try:
        asn = run_cmd(["/usr/bin/lsappinfo", "front"], capture_output=True, text=True, timeout=5).stdout.strip()
        out = run_cmd(["/usr/bin/lsappinfo", "info", "-only", "name", asn], capture_output=True, text=True, timeout=5).stdout
        found = re.search(r'"LSDisplayName"="([^"]*)"', out)
        return found.group(1) if found else "?"
    except (OSError, subprocess.SubprocessError):
        return "?"


def plan_problem(p, plan_id, uid, at=None):
    """(plan, None) or (None, why): the plan file must be the user's own, private, fresh, unused.
    Single use and expiry guard against running a plan twice or late by accident. They are no
    defence against a program running as the user, which can write a new plan at any time: that
    is why the root side re-validates everything in the plan (plan_payload) and every gate."""
    if not re.match(r"^[a-z0-9-]{1,40}$", plan_id or ""):
        return None, "not a plan id"
    path = os.path.join(p.plans, plan_id + ".json")
    if not os.path.lexists(path):
        used = os.path.lexists(path + ".used")
        return None, "plan already used: make a new one with tty-plan" if used else "no such plan"
    plan, why = read_private_json(path, uid)
    if why and why != "unreadable":  # another owner, readable by others, or a symlink (ELOOP)
        return None, "the plan file is not a private file of yours"
    if why or not isinstance(plan, dict) or plan.get("id") != plan_id:
        return None, "the plan file is unreadable"
    try:
        age = (at or now()) - float(plan.get("created", 0))
    except (TypeError, ValueError):
        return None, "the plan file is unreadable"
    if age > PLAN_TTL or age < -5:
        return None, "plan expired (%d s old, valid %d s): make a new one" % (age, PLAN_TTL)
    return plan, None


def claim_plan(p, plan_id):
    path = os.path.join(p.plans, plan_id + ".json")
    try:
        os.rename(path, path + ".used")
        return True
    except OSError:
        return False


def drop_root(uid, gid):
    """For good: real, effective and saved ids all become the user's."""
    if os.getuid() == 0 or os.geteuid() == 0:
        if os.geteuid() != 0:
            os.seteuid(0)
        os.setgroups([])
        os.setgid(gid)
        os.setuid(uid)


def push_bytes(fd, data, check, inject=tiocsti):
    """TIOCSTI in small chunks, waiting for claude to read each one: a full input queue drops
    bytes. `check` runs before each chunk and returns a reason to stop, or None. Returns (bytes
    pushed, why it stopped or None); a failed ioctl is reported with the bytes that went in."""
    pushed = 0
    try:
        for i in range(0, len(data), CHUNK):
            why = check()
            if why:
                return pushed, why
            end = now() + 5
            while queued(fd) > QUEUE_HIGH:
                if now() > end:
                    return pushed, "claude stopped reading its input"
                time.sleep(0.02)
            chunk = data[i : i + CHUNK]
            inject(fd, chunk)
            pushed += len(chunk)
    except OSError as err:
        return pushed + getattr(err, "pushed", 0), os_error_text(err)
    return pushed, None


def wait_drained(fd, seconds):
    """None once claude has read the whole input queue; else why not."""
    end = now() + seconds
    try:
        while now() < end:
            if queued(fd) == 0:
                return None
            time.sleep(0.02)
    except OSError as err:
        return os_error_text(err)
    return "claude did not read the text"


def plan_payload(plan):
    """(body, enter, expected prompt, expect) rebuilt from the plan's kind and text with the same
    encoders and limits as tty-plan. The plan's stored bytes must equal them, and `expect` must be
    the one its kind needs. Raises ValueError."""
    kind, display, expect = plan.get("kind"), plan.get("display"), plan.get("expect")
    if not isinstance(display, str):
        raise ValueError("the plan has no text")
    if kind == "text":
        body, enter, expected = encode_text(display)
    elif kind == "paste":
        body, enter, expected = encode_paste(display)
    elif kind == "keys":
        body, enter, expected = encode_keys(display)
    else:
        raise ValueError("unknown plan kind %r" % kind)
    needs = "question" if kind == "keys" else "idle"
    if expect != needs:
        raise ValueError("a %s push needs expect %s, the plan says %r" % (kind, needs, expect))
    if plan.get("body") != body.hex() or plan.get("enter") != enter.hex():
        raise ValueError("the plan's bytes are not its text's")
    return body, enter, expected, needs


def question_label(records, sid, keys):
    """The option label a single digit picks in the session's open AskUserQuestion, when that is
    knowable (one question, the digit within its options); else None."""
    if not re.match(r"^[1-9]$", (keys or "").strip()):
        return None
    for r in reversed(records):
        payload = r["_payload"]
        if payload.get("session_id") != sid or payload.get("agent_id"):
            continue
        if r["hook"] in ("PermissionRequest", "PreToolUse") and payload.get("tool_name") == QUESTION_TOOL:
            questions = (payload.get("tool_input") or {}).get("questions")
            if not isinstance(questions, list) or len(questions) != 1 or not isinstance(questions[0], dict):
                return None
            options = questions[0].get("options") or []
            n = int(keys.strip())
            if n > len(options) or not isinstance(options[n - 1], dict):
                return None
            return options[n - 1].get("label")
    return None


def hook_verdict(plan, hook, payload, expected_prompt, expected_answer):
    """What one hook says about the push, or None when it is not the push's hook."""
    if plan["expect"] == "idle" and hook == "UserPromptSubmit":
        got = payload.get("prompt") or ""
        if got.strip() == expected_prompt.strip():
            return "prompt-exact"
        return "prompt-different %s" % json.dumps(short(got, 60), ensure_ascii=False)
    if plan["expect"] == "question" and hook == "PostToolUse" and payload.get("tool_name") == QUESTION_TOOL:
        answers = question_answers(payload)
        shown = json.dumps(answers, ensure_ascii=False)
        if expected_answer is None:
            return "answered-unchecked %s" % shown
        if answers == [expected_answer]:
            return "answered %s" % shown
        return "answered-other %s (expected %s)" % (shown, json.dumps([expected_answer], ensure_ascii=False))
    return None


def confirm(p, plan, since, expected_prompt, expected_answer):
    """Delivery as the session reports it: the UserPromptSubmit with the text (outer whitespace
    aside), or for a question the AskUserQuestion's PostToolUse, checked against the option the
    key picks when that is knowable."""
    end = now() + CONFIRM_WAIT
    while now() < end:
        for r in load_records(p):
            payload = r["_payload"]
            if payload.get("session_id") != plan["session_id"] or payload.get("agent_id") or r.get("start", 0) <= since:
                continue
            verdict = hook_verdict(plan, r["hook"], payload, expected_prompt, expected_answer)
            if verdict:
                return verdict
        time.sleep(0.25)
    return "nothing within %d s" % CONFIRM_WAIT


def sudo_line(plan_id):
    python, problem = root_python()
    if problem:
        return None, "no Python whose files only root can change: %s" % problem
    return "sudo %s -I %s tty-push %s" % (python, ROOT_COPY, plan_id), None


def cmd_tty_push(args):
    args = list(args)
    unprivileged = flag(args, "--unprivileged")
    if len(args) != 1:
        die("usage: sudo PYTHON -I %s tty-push PLAN, as tty-plan prints it (or tty-push PLAN --unprivileged, without sudo)" % ROOT_COPY)
    if unprivileged:
        if os.geteuid() == 0 or os.getuid() == 0:
            die("--unprivileged is for running without sudo")
        uid, gid = os.getuid(), os.getgid()
        p = Paths(default_root())
    else:
        if os.geteuid() != 0 or not os.environ.get("SUDO_UID"):
            die("tty-push needs root: run the sudo command tty-plan printed (or add --unprivileged to see it refused)")
        problem = root_code_problem()
        if problem:
            die("refusing to run as root: %s. Root runs only the root-owned copy %s with a root-owned Python, "
                "as tty-plan prints it; `rpl6 setup` shows how to install it" % (problem, ROOT_COPY))
        uid, gid = int(os.environ["SUDO_UID"]), int(os.environ.get("SUDO_GID", "20"))
        if uid == 0:
            die("run sudo from your own account, not from root")
        user_home = os.path.realpath(pwd.getpwuid(uid).pw_dir)
        become_user(uid, gid)  # from here on root only for the TIOCSTI ioctl itself
        p = Paths(os.path.join(user_home, "nakama-rpl6-probe"))
        if root_problem(p.root, user_home):
            die("refusing: %s" % root_problem(p.root, user_home))
        for path in (p.root, p.capture, p.plans, p.records):
            st = os.lstat(path)
            if st.st_uid != uid or not stat.S_ISDIR(st.st_mode):
                die("refusing: %s is not your own folder" % path)
    require_setup(p)
    plan, problem = plan_problem(p, args[0], uid)
    payload = None
    if not problem:
        try:
            payload = plan_payload(plan)
        except ValueError as err:
            problem = "the plan does not hold: %s" % err
    if not problem and not claim_plan(p, plan["id"]):
        problem = "plan already used"
    if problem:
        drop_root(uid, gid)
        label = args[0] if re.match(r"^[a-z0-9-]{1,40}$", args[0]) else "?"
        log_event(p, now(), "cli -", "PLAN %s refused at push: %s" % (label, problem))
        die("refused: " + problem, 1)
    body, enter, expected_prompt, expect = payload
    total = len(body) + len(enter)
    who = "cli %s" % str(plan.get("session_id"))[:8]
    records = load_records(p)
    s = next((x for x in sessions(p, records) if x["session_id"] == plan.get("session_id")), None)

    def fail(why, pushed=0):
        drop_root(uid, gid)
        if pushed:
            why = "%s; %d of %d bytes were pushed and may sit in the session's input line: clear it by hand" % (why, pushed, total)
        entry = {"t": now(), "case": plan.get("case"), "plan": plan["id"], "session_id": plan.get("session_id"), "kind": plan["kind"],
                 "display": plan["display"], "root": not unprivileged, "refused": why, "pushed_bytes": pushed}
        append_line(p.pushed, json.dumps(entry, ensure_ascii=False))
        log_event(p, now(), who, "PUSH %s refused: %s" % (plan.get("case"), why))
        print("RESULT tty-push case=%s refused=%s pushed-bytes=%d" % (plan.get("case"), json.dumps(why), pushed))
        sys.exit(1)

    if s is None:
        fail("the plan's session is no longer in the hooks")
    if str(s.get("claude_pid")) != str(plan.get("claude_pid")):
        fail("the session's process changed since the plan")
    problem = gate(p, s, expect, uid, records)
    if problem:
        fail(problem)
    info = proc_info(s["claude_pid"])
    if not info or info["tty"] != plan.get("tty"):
        fail("the session's terminal changed since the plan")
    if info["tty"] == own_tty():
        fail("the target is the terminal this command runs in: run Control in another app")
    device = tty_device(info["tty"])
    try:
        fd = os.open(device, os.O_RDWR | os.O_NOCTTY | os.O_NOFOLLOW)  # as the user: the device is theirs
    except OSError as err:
        fail("cannot open %s: %s" % (device, os.strerror(err.errno)))
    st = os.fstat(fd)
    if not stat.S_ISCHR(st.st_mode) or st.st_uid != uid:
        os.close(fd)
        fail("%s is not a terminal of yours" % device)
    expected_answer = question_label(records, s["session_id"], plan["display"]) if plan["kind"] == "keys" else None
    front_before = frontmost()

    def recheck():
        return gate(p, s, expect, uid)

    def inject(fd_, data):
        with as_root():
            tiocsti(fd_, data)

    t0 = now()
    pushed, why = push_bytes(fd, body, recheck, inject)
    if not why and enter:
        why = wait_drained(fd, 5)
        if not why:
            time.sleep(0.15)
            why = process_problem(p, s, uid)
        if not why:
            n, why = push_bytes(fd, enter, lambda: None, inject)
            pushed += n
    os.close(fd)
    t1 = now()
    if why:
        fail(why, pushed)
    drop_root(uid, gid)
    front_after = frontmost()
    entry = {"t": t0, "case": plan.get("case"), "plan": plan["id"], "session_id": plan["session_id"], "kind": plan["kind"],
             "display": plan["display"], "root": not unprivileged, "tty": plan["tty"], "terminal": plan.get("terminal"),
             "pushed_bytes": pushed, "push_ms": int((t1 - t0) * 1000), "front_before": front_before, "front_after": front_after}
    log_event(p, t0, who, "PUSH %s %s %s into %s (%s), %d bytes in %d ms; front %s -> %s" % (
        plan.get("case"), plan["kind"], json.dumps(plan["display"], ensure_ascii=False), plan["tty"], plan.get("terminal"), pushed,
        entry["push_ms"], front_before, front_after))
    print("pushed %d bytes into %s in %d ms; waiting up to %d s for the session's hook" % (pushed, plan["tty"], entry["push_ms"], CONFIRM_WAIT))
    entry["hook"] = confirm(p, plan, t0 - 0.5, expected_prompt, expected_answer)
    entry["front_end"] = frontmost()
    append_line(p.pushed, json.dumps(entry, ensure_ascii=False))
    log_event(p, now(), who, "PUSH %s hook: %s" % (plan.get("case"), entry["hook"]))
    print("RESULT tty-push case=%s root=%s hook=%s bytes=%d ms=%d front-before=%s front-after=%s front-end=%s terminal=%s" % (
        plan.get("case"), not unprivileged, entry["hook"], pushed, entry["push_ms"], json.dumps(front_before),
        json.dumps(front_after), json.dumps(entry["front_end"]), json.dumps(plan.get("terminal"))))


# ----------------------------------------------------------------------------------------------
# Report


def parse_time(value):
    if isinstance(value, (int, float)):
        return value / 1000.0 if value > 1e11 else float(value)
    if isinstance(value, str):
        for fmt in ("%Y-%m-%dT%H:%M:%S.%f%z", "%Y-%m-%dT%H:%M:%S%z"):
            try:
                return datetime.datetime.strptime(value.replace("Z", "+0000"), fmt).timestamp()
            except ValueError:
                continue
    return None


def path_slug(path):
    """How Claude Code names a project folder after a path: every other character becomes a dash."""
    return re.sub(r"[^A-Za-z0-9]", "-", path)


class Redactor:
    def __init__(self, p, home=HOME):
        self.root = p.root
        self.home = home
        self.labels = {}

    def session(self, sid):
        if sid not in self.labels:
            self.labels[sid] = "session#%d" % (len(self.labels) + 1)
        return self.labels[sid]

    def know(self, sids):
        """Label these sessions now, so their ids and 8-character prefixes are redacted anywhere."""
        for sid in sids:
            self.session(sid)

    def prefix(self, short_id):
        match = [sid for sid in self.labels if sid.startswith(short_id)]
        return self.labels[match[0]] if len(match) == 1 else short_id

    def __call__(self, text):
        text = str(text)
        text = text.replace(self.root, "<probe>").replace(path_slug(self.root), "<probe>")
        text = text.replace(self.home, "~").replace(path_slug(self.home), "~")
        text = re.sub(r"/Users/[^/\s\"'<>]+", "/Users/<user>", text)
        text = re.sub(r"-Users-[A-Za-z0-9_]+", "-Users-<user>", text)
        for sid, label in self.labels.items():
            text = text.replace(sid, label)
        text = re.sub(r"\b[0-9a-f]{8}\b", lambda m: self.prefix(m.group(0)), text)
        text = re.sub(r"/[\w./-]*cc-socks/\d+\.sock", "<socket>", text)
        text = re.sub(r"local_[0-9a-fA-F-]{8,}", "local_<id>", text)
        text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<uuid>", text)
        text = re.sub(r"\b(pid|Pid|PID)( |=|\":)(\d+)", r"\1\2<pid>", text)
        text = re.sub(r"\b[0-9a-f]{32,}\b", "<hex>", text)
        return text


def content_text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(b.get("text", "") for b in content if isinstance(b, dict) and b.get("type") == "text")
    return ""


def transcript_rows(path, red, t0=0):
    rows = []
    try:
        f = open(path, encoding="utf-8", errors="replace")
    except OSError as err:
        return [(t0, red("transcript unreadable: %s" % err))]
    with f:
        for raw in f:
            try:
                line = json.loads(raw)
            except ValueError:
                continue
            if not isinstance(line, dict):
                continue
            t = parse_time(line.get("timestamp")) or 0
            kind = line.get("type")
            if kind == "user":
                message = line.get("message") or {}
                content = message.get("content")
                if isinstance(content, list) and any(isinstance(b, dict) and b.get("type") == "tool_result" for b in content):
                    continue
                origin = line.get("origin")
                fields = ["origin=%s" % json.dumps(origin, ensure_ascii=False) if origin is not None else "origin=none"]
                for key in ("isMeta", "promptSource", "turnOrigin", "permissionMode", "clientPlatform", "sentAtMs"):
                    if key in line:
                        fields.append("%s=%s" % (key, json.dumps(line[key])))
                rows.append((t, "TRANSCRIPT user %s\n      content: %s" % (" ".join(fields), json.dumps(short(content_text(content), 900), ensure_ascii=False))))
            elif kind == "attachment":
                att = line.get("attachment") or {}
                if att.get("type") in ("queued_command", "hook_additional_context"):
                    rows.append((t, "TRANSCRIPT attachment %s origin=%s prompt=%s" % (att.get("type"), json.dumps(att.get("origin"), ensure_ascii=False),
                                                                                  json.dumps(short(att.get("prompt", ""), 300), ensure_ascii=False))))
            elif kind == "assistant":
                message = line.get("message") or {}
                for block in message.get("content") or []:
                    if not isinstance(block, dict):
                        continue
                    if block.get("type") == "text" and block.get("text", "").strip():
                        rows.append((t, "CLAUDE text %s" % json.dumps(short(block["text"], 400), ensure_ascii=False)))
                    elif block.get("type") == "tool_use":
                        ti = block.get("input") or {}
                        detail = ti.get("command") if isinstance(ti, dict) else None
                        if detail is None and isinstance(ti, dict):
                            detail = short(json.dumps(ti, ensure_ascii=False), 300)
                        rows.append((t, "CLAUDE tool_use %s %s" % (block.get("name"), json.dumps(short(detail or "", 300), ensure_ascii=False))))
    return [(t, red(text)) for t, text in rows]


def plan_refusal_row(line, red):
    """A refused plan from events.log as (time, text), with the session id prefix as its label."""
    m = re.match(r"^(\d\d-\d\d \d\d:\d\d:\d\d\.\d{3})  cli (\S+)\s+(PLAN \S+ refused(?: at push)?: .*)$", line.rstrip("\n"))
    if not m:
        return None
    try:
        t = datetime.datetime.strptime("%d-%s" % (datetime.date.today().year, m.group(1)), "%Y-%m-%d %H:%M:%S.%f").timestamp()
    except ValueError:
        return None
    who = red.prefix(m.group(2)) if m.group(2) != "-" else "-"
    head, rest = m.group(3).split(" refused", 1)
    return t, red("%s %s refused%s" % (head, who, rest))


def cmd_report(_args):
    p = Paths(default_root())
    require_setup(p)
    red = Redactor(p)
    rows = []
    info = read_json(os.path.join(p.capture, "setup.json"), {})
    print("RPL-P6 report. macOS %s, Claude Code %s, Claude Desktop %s" % (info.get("macos"), info.get("claude_version"), info.get("desktop_version")))
    records = load_records(p)
    wanted = set()
    os.makedirs(p.transcripts, mode=0o700, exist_ok=True)
    red.know(s["session_id"] for s in sorted(sessions(p, records), key=lambda s: s["first"]))
    for s in sessions(p, records):
        path = s.get("transcript_path")
        if s.get("launcher") != "cli" or not path or not os.path.realpath(path).startswith(p.config + os.sep):
            continue
        wanted.add(s["session_id"])
        try:
            shutil.copyfile(path, os.path.join(p.transcripts, "cli-%s.jsonl" % safe_name(s["session_id"])))
        except OSError:
            pass
        rows.append((s["first"] - 0.001, "== transcript of %s" % red.session(s["session_id"])))
        rows += transcript_rows(path, red, s["first"])
    for r in records:
        payload = r["_payload"]
        if payload.get("session_id") not in wanted or payload.get("agent_id"):
            continue
        who = red.session(payload["session_id"])
        if r["hook"] == "UserPromptSubmit":
            rows.append((r["start"], red("HOOK %s UserPromptSubmit mode=%s prompt=%s" % (who, payload.get("permission_mode"), json.dumps(short(payload.get("prompt", ""), 600), ensure_ascii=False)))))
        elif r["hook"] in ("Notification", "PermissionRequest", "SessionStart", "Stop") or (r["hook"] == "PostToolUse" and payload.get("tool_name") == QUESTION_TOOL):
            rows.append((r["start"], red("HOOK %s %s %s" % (who, r["hook"], hook_summary(r["hook"], payload)))))
    for path, label in ((p.pushed, "PUSH"), (p.notes, "NOTE")):
        try:
            with open(path, encoding="utf-8") as f:
                for raw in f:
                    e = json.loads(raw)
                    if label == "NOTE":
                        rows.append((e["t"], red("NOTE %s: %s" % (e.get("step"), e.get("text")))))
                        continue
                    detail = ("refused: %s" % e["refused"]) if e.get("refused") else "hook=%s bytes=%s ms=%s front %s -> %s -> %s" % (
                        e.get("hook"), e.get("pushed_bytes"), e.get("push_ms"), e.get("front_before"), e.get("front_after"), e.get("front_end"))
                    rows.append((e["t"], red("PUSH %s %s %s %s root=%s %s %s" % (
                        e.get("case"), red.session(e.get("session_id")), e.get("kind"), json.dumps(e.get("display"), ensure_ascii=False),
                        e.get("root"), e.get("terminal", ""), detail))))
        except (OSError, ValueError):
            pass
    try:
        with open(p.log, encoding="utf-8", errors="replace") as f:
            for line in f:
                row = plan_refusal_row(line, red)
                if row:
                    rows.append(row)
    except OSError:
        pass
    rows.sort(key=lambda r: r[0])
    for t, text in rows:
        print("%s  %s" % (clock(t) if t else " " * 18, text))
    files = sorted(n for n in os.listdir(p.play_cli) if n.startswith("probe-")) if os.path.isdir(p.play_cli) else []
    print("files in play-cli: %s" % (", ".join(files) or "none"))


# ----------------------------------------------------------------------------------------------
# Cleanup


def cmd_cleanup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.isdir(p.records):
        die("not set up: run `rpl6 setup` first")
    if os.path.exists(p.closed):
        print("cleanup ran before: retrying what is left")
    keys = os.path.join(p.config, "sessions")
    if os.path.isdir(keys):
        for name in os.listdir(keys):
            if name.endswith(".key"):
                os.remove(os.path.join(keys, name))
        print("deleted the session key files in %s" % keys)
    path = os.path.join(p.config, "settings.json")
    if os.path.exists(path):
        os.remove(path)
        print("removed hooks: %s" % path)
    for name in os.listdir(p.plans) if os.path.isdir(p.plans) else []:
        if name.endswith(".json"):
            os.rename(os.path.join(p.plans, name), os.path.join(p.plans, name + ".used"))
    print("unused plans retired")
    claude = shutil.which("claude")
    item, kind, status = keychain_status(p)
    print("keychain: %s" % status)
    if claude and os.path.isdir(p.config) and item:
        env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        env["CLAUDE_CONFIG_DIR"] = p.config
        out = subprocess.run([claude, "auth", "logout"], env=env, capture_output=True, text=True, timeout=60)
        gone = item not in (keychain_items() or {})
        print("signed the isolated login out: %s" % ("yes, its item is gone" if out.returncode == 0 and gone else "check by hand (exit %d, item still there: %s); `rpl6 cleanup` can be run again" % (out.returncode, not gone)))
    elif kind == "none":
        print("nothing to sign out")
    elif claude and os.path.isdir(p.config):
        print("NOT signing out: the probe's keychain item cannot be told apart from your normal one. Remove it by hand: "
              "Keychain Access > login > search \"Claude Code-credentials-\" > the item created during the probe > Delete. "
              "Never delete the item named exactly \"Claude Code-credentials\": that is your normal login.")
    write_private(p.closed, b"")
    if os.path.lexists(ROOT_COPY_DIR):
        print("the root-owned copy is still installed. Remove it yourself:\n  sudo rm -r %s" % ROOT_COPY_DIR)
    print("kept %s for the write-up; `purge` deletes the folder. Run `sudo -k` to drop sudo's cached password." % p.capture)


def cmd_purge(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.exists(p.closed):
        die("run `cleanup` first")
    try:
        answer = input("delete %s and everything in it? [y/N] " % p.root).strip().lower()
    except EOFError:
        answer = ""
    if answer in ("y", "yes"):
        shutil.rmtree(p.root)
        print("deleted %s" % p.root)


# ----------------------------------------------------------------------------------------------
# Self-test


def cmd_selftest(_args):
    failed = []

    def check(name, got, want):
        ok = got == want
        print("%s %s%s" % ("ok  " if ok else "FAIL", name, "" if ok else ": got %r, want %r" % (got, want)))
        if not ok:
            failed.append(name)

    tmp = tempfile.mkdtemp(prefix="selftest-")
    p = Paths(os.path.join(tmp, "nakama-rpl6-probe"))
    for d in (p.root, p.bin, p.config, p.play_cli, p.capture, p.records, p.plans):
        os.makedirs(d, mode=0o700)
    sid = "11111111-2222-3333-4444-555555555555"

    def rec(hook, t, **payload):
        payload.setdefault("session_id", sid)
        return {"hook": hook, "start": t, "env": {"CLAUDE_CODE_ENTRYPOINT": "cli", "CLAUDE_PID": "4242", "CLAUDE_CONFIG_DIR": p.config},
                "_payload": dict(payload, cwd=p.play_cli)}

    start = rec("SessionStart", 1)
    stop = rec("Stop", 3)
    check("state: Stop is idle", session_state([start, rec("UserPromptSubmit", 2), stop], sid), ("idle", "idle"))
    check("state: a prompt is busy", session_state([start, rec("UserPromptSubmit", 2)], sid)[0], "busy")
    check("state: a Bash permission is busy", session_state([start, rec("PermissionRequest", 4, tool_name="Bash")], sid),
          ("busy", "a permission request is open (Bash)"))
    check("state: an AskUserQuestion permission is a question", session_state([start, rec("PermissionRequest", 4, tool_name=QUESTION_TOOL)], sid)[0], "question")
    check("state: an AskUserQuestion PreToolUse is a question", session_state([start, rec("PreToolUse", 4, tool_name=QUESTION_TOOL)], sid)[0], "question")
    check("state: a question stays one through Notification", session_state(
        [start, rec("PermissionRequest", 4, tool_name=QUESTION_TOOL), rec("Notification", 5, notification_type="permission_prompt")], sid)[0], "question")
    check("state: a permission reminder after Stop is busy", session_state([start, stop, rec("Notification", 4, notification_type="permission_prompt")], sid)[0], "busy")
    check("state: an idle reminder after Stop is idle", session_state([start, stop, rec("Notification", 4, notification_type="idle_prompt")], sid)[0], "idle")
    check("state: answered question then Stop is idle", session_state(
        [start, rec("PermissionRequest", 4, tool_name=QUESTION_TOOL), rec("PostToolUse", 5, tool_name=QUESTION_TOOL), rec("Stop", 6)], sid)[0], "idle")
    check("state: sub-agent hooks are ignored", session_state([start, stop, rec("PreToolUse", 4, tool_name="Bash", agent_id="a1")], sid)[0], "idle")
    check("state: unknown session", session_state([start, stop], "other")[0], "busy")

    rows = sessions(p, [start, stop])
    check("sessions: a probe cli session is a target", rows[0]["problem"], None)
    other = rec("Stop", 3)
    other["env"]["CLAUDE_CONFIG_DIR"] = "/elsewhere"
    check("sessions: another config is never a target", sessions(p, [other])[0]["problem"], "not a terminal session of the probe's own config")
    elsewhere = rec("Stop", 3)
    elsewhere["_payload"]["cwd"] = "/tmp"
    check("sessions: another folder is never a target", sessions(p, [elsewhere])[0]["problem"], "not a session in the probe's play-cli folder")
    desk = rec("Stop", 3)
    desk["env"]["CLAUDE_CODE_ENTRYPOINT"] = "claude-desktop"
    check("sessions: a Desktop session is never a target", sessions(p, [desk])[0]["problem"], "not a terminal session of the probe's own config")
    check("target: prefix that matches nothing", find_target(p, "zzzz", [start, stop])[0], None)
    sid2 = "66666666-7777-8888-9999-000000000000"
    later = [start, rec("SessionStart", 2, session_id=sid2), rec("Stop", 4, session_id=sid2)]
    by_sid = {s["session_id"]: s for s in sessions(p, later)}
    check("sessions: an older id on the same process is superseded", str(by_sid[sid]["problem"]).startswith("superseded"), True)
    check("sessions: the newest id on the process is the target", by_sid[sid2]["problem"], None)
    check("target: cli picks the newest id on the process", (find_target(p, "cli", later)[0] or {}).get("session_id"), sid2)
    ended_newest = later + [rec("SessionEnd", 5, session_id=sid2)]
    by_sid = {s["session_id"]: s for s in sessions(p, ended_newest)}
    check("sessions: an older id stays superseded when the newest ended", str(by_sid[sid]["problem"]).startswith("superseded"), True)
    check("target: no target once the newest id ended", find_target(p, "cli", ended_newest)[0], None)
    check("target: a superseded id is refused by the gate", str(gate(p, find_target(p, sid[:8], later)[0], "idle", os.getuid(), later)).startswith(
        "not a probe target: superseded"), True)

    s = rows[0]
    fg = {"uid": os.getuid(), "pgid": 4242, "tpgid": 4242, "ppid": 1, "stat": "S+", "tty": "ttys009", "comm": "claude"}
    env = {"CLAUDE_CONFIG_DIR": p.config}
    check("process: foreground claude with the probe config", process_problem(p, s, os.getuid(), fg, env), None)
    check("process: suspended by the shell", "not in the foreground" in str(process_problem(p, s, os.getuid(), dict(fg, tpgid=999, stat="S"), env)), True)
    check("process: stopped", "claude is stopped" in str(process_problem(p, s, os.getuid(), dict(fg, stat="T+"), env)), True)
    check("process: a program in front", "not in the foreground" in str(process_problem(p, s, os.getuid(), dict(fg, tpgid=777), env)), True)
    check("process: no terminal", "no terminal" in str(process_problem(p, s, os.getuid(), dict(fg, tty="??"), env)), True)
    check("process: another user", process_problem(p, s, os.getuid(), dict(fg, uid=fg["uid"] + 1), env), "the session's process belongs to another user")
    check("process: not claude", "is not claude" in str(process_problem(p, s, os.getuid(), dict(fg, comm="/bin/zsh"), env)), True)
    check("process: real config", process_problem(p, s, os.getuid(), fg, {"CLAUDE_CONFIG_DIR": REAL_CLAUDE_DIR}),
          "the session's process does not run with the probe's CLAUDE_CONFIG_DIR")
    check("process: no config at all", process_problem(p, s, os.getuid(), fg, {}), "the session's process does not run with the probe's CLAUDE_CONFIG_DIR")
    for exe, want in (("claude", True), ("/u/.local/bin/claude", True), ("/u/.local/share/claude/versions/2.1.332", True),
                      ("/A/claude.app/Contents/MacOS/claude", True), ("node", False), ("/tmp/claudette", False),
                      ("/tmp/myclaude", False), ("/tmp/claude/versions/x", False)):
        check("process: %s is %sclaude" % (exe, "" if want else "not "), is_claude_executable(exe), want)
    check("tty: ttys009", tty_device("ttys009"), "/dev/ttys009")
    check("tty: ?? refused", tty_device("??"), None)
    check("tty: path tricks refused", tty_device("../disk0"), None)

    check("encode: text", encode_text("yes"), (b"yes", b"\r", "yes"))
    check("encode: paste", encode_paste("one\\ntwo"), (b"\x1b[200~one\rtwo\x1b[201~", b"\r", "one\ntwo"))
    check("encode: keys", encode_keys("2, enter"), (b"2\r", b"", None))
    check("encode: arrow keys", encode_keys("down,down,enter")[0], b"\x1b[B\x1b[B\r")
    for bad, fn in (("a\x1b[201~b", encode_text), ("two\nlines", encode_text), ("\x03", encode_text), ("x" * 2001, encode_text),
                    ("a\x1bb", encode_paste), ("", encode_text), ("rm", encode_keys), ("text:a\rb", encode_keys), (",".join(["down"] * 30), encode_keys)):
        try:
            fn(bad)
            check("encode: refuses %r" % short(bad, 20), "accepted", "refused")
        except ValueError:
            check("encode: refuses %r" % short(bad, 20), "refused", "refused")

    plan = {"id": "t2-abcd1234", "created": now()}
    write_json_atomic(os.path.join(p.plans, "t2-abcd1234.json"), plan)
    check("plan: fresh and private", plan_problem(p, "t2-abcd1234", os.getuid())[1], None)
    check("plan: someone else's", plan_problem(p, "t2-abcd1234", os.getuid() + 1)[1], "the plan file is not a private file of yours")
    check("plan: expired", "plan expired" in str(plan_problem(p, "t2-abcd1234", os.getuid(), now() + PLAN_TTL + 1)[1]), True)
    check("plan: bad id", plan_problem(p, "../x", os.getuid())[1], "not a plan id")
    os.chmod(os.path.join(p.plans, "t2-abcd1234.json"), 0o644)
    check("plan: readable by others", plan_problem(p, "t2-abcd1234", os.getuid())[1], "the plan file is not a private file of yours")
    os.chmod(os.path.join(p.plans, "t2-abcd1234.json"), 0o600)
    check("plan: claimed once", claim_plan(p, "t2-abcd1234"), True)
    check("plan: not twice", claim_plan(p, "t2-abcd1234"), False)
    check("plan: used", plan_problem(p, "t2-abcd1234", os.getuid())[1], "plan already used: make a new one with tty-plan")

    link = os.path.join(p.plans, "t3-abcd1234.json")
    os.symlink(os.path.join(p.plans, "t2-abcd1234.json.used"), link)
    check("plan: a symlink is refused", plan_problem(p, "t3-abcd1234", os.getuid())[1], "the plan file is not a private file of yours")
    os.remove(link)

    def plan_of(kind, display, expect):
        enc = {"text": encode_text, "paste": encode_paste, "keys": encode_keys}[kind]
        body, enter, _ = enc(display)
        return {"kind": kind, "display": display, "expect": expect, "body": body.hex(), "enter": enter.hex()}

    def payload_problem(plan):
        try:
            plan_payload(plan)
            return None
        except ValueError as err:
            return str(err)

    check("payload: a text plan holds", plan_payload(plan_of("text", "yes", "idle"))[3], "idle")
    check("payload: a keys plan holds", plan_payload(plan_of("keys", "2", "question"))[:2], (b"2", b""))
    check("payload: expect busy refused", "needs expect idle" in str(payload_problem(plan_of("text", "yes", "busy"))), True)
    check("payload: keys at idle refused", "needs expect question" in str(payload_problem(plan_of("keys", "2", "idle"))), True)
    swapped = dict(plan_of("text", "yes", "idle"), body=b"rm -rf ~".hex())
    check("payload: bytes other than the text refused", payload_problem(swapped), "the plan's bytes are not its text's")
    escaped = dict(plan_of("text", "yes", "idle"), display="yes\x1b[201~")
    check("payload: an escape in the text refused", payload_problem(escaped) is not None, True)
    long_text = dict(plan_of("text", "yes", "idle"), display="x" * (MAX_TEXT + 1))
    check("payload: over the byte cap refused", payload_problem(long_text) is not None, True)
    check("payload: unknown kind refused", "unknown plan kind" in str(payload_problem(dict(plan_of("text", "yes", "idle"), kind="raw"))), True)

    question = rec("PermissionRequest", 4, tool_name=QUESTION_TOOL, tool_input={"questions": [{"question": "Which?", "options": [
        {"label": "Red"}, {"label": "Green"}, {"label": "Blue"}]}]})
    check("question: key 2 picks Green", question_label([start, question], sid, "2"), "Green")
    check("question: key 4 is unknowable", question_label([start, question], sid, "4"), None)
    check("question: arrows are unknowable", question_label([start, question], sid, "down,enter"), None)
    idle_plan, q_plan = {"expect": "idle"}, {"expect": "question"}
    check("verdict: prompt with outer whitespace", hook_verdict(idle_plan, "UserPromptSubmit", {"prompt": " yes\n"}, "yes", None), "prompt-exact")
    check("verdict: another prompt", hook_verdict(idle_plan, "UserPromptSubmit", {"prompt": "no"}, "yes", None).split()[0], "prompt-different")
    answered = {"tool_name": QUESTION_TOOL, "tool_response": {"answers": {"Which?": "Green"}}}
    check("verdict: the expected answer", hook_verdict(q_plan, "PostToolUse", answered, None, "Green"), 'answered ["Green"]')
    check("verdict: another answer", hook_verdict(q_plan, "PostToolUse", answered, None, "Red").split()[0], "answered-other")
    check("verdict: unknowable answer", hook_verdict(q_plan, "PostToolUse", answered, None, None).split()[0], "answered-unchecked")

    r_fd, w_fd = os.pipe()
    os.close(r_fd)
    os.close(w_fd)
    check("push: FIONREAD failing is reported as such", push_bytes(r_fd, b"abc", lambda: None), (0, "FIONREAD failed: errno 9 (Bad file descriptor)"))
    check("push: drain check failing is reported", wait_drained(r_fd, 1), "FIONREAD failed: errno 9 (Bad file descriptor)")

    def half(fd, data):
        err = OSError(13, os.strerror(13))
        err.call, err.pushed = "TIOCSTI", 3
        raise err

    master, slave = pty.openpty()
    check("push: a refusal mid-chunk counts what went in", push_bytes(slave, b"abcdef", lambda: None, half),
          (3, "TIOCSTI refused by macOS: errno 13 (Permission denied)"))
    check("push: TIOCSTI on a terminal that is not ours", push_bytes(slave, b"abc", lambda: None)[0], 0)
    os.close(master)
    os.close(slave)

    mine = os.path.join(tmp, "mine.py")
    write_private(mine, b"")
    check("root code: a file of the user's is refused", "is not owned by root" in str(chain_problem(mine)), True)
    check("root code: this checkout is refused", root_code_problem(mine) is not None, True)
    check("root code: a system binary is root's alone", chain_problem("/bin/ls"), None)

    check("root: the real ~/.claude refused", root_problem(REAL_CLAUDE_DIR) is not None, True)
    check("root: home refused", root_problem(HOME) is not None, True)
    check("root: a probe folder", root_problem(p.root), None)

    env_blob = struct.pack("<i", 2) + b"/path/claude\0\0\0claude\0--x\0CLAUDE_CONFIG_DIR=/a b\0HOME=/h\0\0junk"
    check("procargs: env parsed", parse_procargs(env_blob), {"CLAUDE_CONFIG_DIR": "/a b", "HOME": "/h"})

    body = b'{"main":".vite/build/launcher.js"}'
    js = b'x;var Ze=["remote-debugging-port","remote-debugging-pipe","host-rules"];h8("a debugging or network-override switch is present on the command line");function h8(e){writeSync(2,`Claude: refusing to start \\u2014 ${e}.`)}CLAUDE_CDP_AUTH;ed25519'
    tree = {"files": {"package.json": {"size": len(body), "offset": "0"},
                      ".vite": {"files": {"build": {"files": {"index.pre.js": {"size": len(js), "offset": str(len(body))}}}}}}}
    header_json = json.dumps(tree).encode()
    pickle = struct.pack("<II", len(header_json) + 4, len(header_json)) + header_json
    asar = os.path.join(tmp, "app.asar")
    with open(asar, "wb") as f:
        f.write(struct.pack("<II", 4, len(pickle)) + pickle + body + js)
    files = asar_files(asar, ["package.json", ".vite/build/index.pre.js", "missing.js"])
    check("asar: files read", sorted(files), [".vite/build/index.pre.js", "package.json"])
    facts = asar_findings(files[".vite/build/index.pre.js"])
    check("asar: refusal found", facts["refuses"], True)
    check("asar: switches found", facts["switches"], ["remote-debugging-port", "remote-debugging-pipe", "host-rules"])
    check("asar: token exception found", facts["signed_test_token"], True)

    red = Redactor(p)
    check("redact: probe path and ids", red("%s/x local_0123456789ab %s pid=99" % (p.root, sid)), "<probe>/x local_<id> <uuid> pid=<pid>")
    red = Redactor(p, home="/Users/someone")
    red.know([sid])
    missing = os.path.join(p.config, "projects", path_slug(p.play_cli), sid + ".jsonl")
    line = transcript_rows(missing, red, 7)[0]
    check("redact: unreadable transcript line", (line[0], p.root in line[1], path_slug(p.root) in line[1], sid in line[1]), (7, False, False, False))
    check("redact: another home and its slug", red("/Users/someone/a /Users/other/b -Users-other-c"), "~/a /Users/<user>/b -Users-<user>-c")
    check("redact: known id prefixes", red("ids %s then 99999999" % sid[:8]), "ids session#1 then 99999999")
    row = plan_refusal_row("12-06 21:18:26.100  cli %s         PLAN R1 refused: hooks: open (%s/x)\n" % (sid[:8], p.root), red)
    check("redact: refused plan line", row and row[1], "PLAN R1 session#1 refused: hooks: open (<probe>/x)")
    row = plan_refusal_row("12-06 21:18:26.100  cli -                PLAN r5-abcd1234 refused at push: plan already used\n", red)
    check("redact: refused push line", row and row[1], "PLAN r5-abcd1234 - refused at push: plan already used")
    check("answers: from tool_response", question_answers({"tool_response": {"answers": {"Which?": "green"}}}), ["green"])
    shutil.rmtree(tmp)
    print("RESULT selftest failed=%d" % len(failed))
    sys.exit(1 if failed else 0)


COMMANDS = {
    "setup": cmd_setup,
    "cli": cmd_cli,
    "watch": cmd_watch,
    "sessions": cmd_sessions,
    "note": cmd_note,
    "idle": cmd_idle,
    "asar-check": cmd_asar_check,
    "desktop-pipe-check": cmd_desktop_pipe_check,
    "tiocsti-self": cmd_tiocsti_self,
    "tty-plan": cmd_tty_plan,
    "tty-push": cmd_tty_push,
    "report": cmd_report,
    "cleanup": cmd_cleanup,
    "purge": cmd_purge,
    "selftest": cmd_selftest,
}


def main(argv):
    if len(argv) >= 2 and argv[0] == "hook":
        try:
            run_hook(argv[1])
        except Exception:
            if argv[1] == "PermissionRequest":
                sys.stdout.write("{}")
        return
    if not argv or argv[0] not in COMMANDS:
        print(__doc__)
        sys.exit(0 if not argv else 2)
    if os.environ.get("CLAUDECODE") or os.environ.get("CLAUDE_CODE_SESSION_ID"):
        if argv[0] not in ("selftest", "asar-check", "tiocsti-self"):
            die("run this from a terminal app (Terminal, VS Code), not from inside a Claude session")
    COMMANDS[argv[0]](argv[1:])


if __name__ == "__main__":
    main(sys.argv[1:])
