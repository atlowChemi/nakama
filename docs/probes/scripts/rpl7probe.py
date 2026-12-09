#!/usr/bin/python3 -I
"""RPL-P7: images as the user, and a minimized Claude Desktop restored out of sight. The probe kit.

Steps: docs/probes/RPL-P7-images-and-offscreen.md. Standard library only, Python 3.9 (macOS's
/usr/bin/python3). Desktop needs the Swift helper rpl7-ax.swift, built together with RPL-P5's
rpl5-ax.swift (both beside this file; `setup` compiles them with the Xcode Command Line Tools).

It reuses RPL-P5's Desktop machinery (Accessibility, the gate, the hook-confirmed send) and
RPL-P6's terminal machinery (TIOCSTI as root from a root-owned copy, one-shot plans), and adds:

  Part O  a minimized Desktop window restored without being seen: moved off-screen before or right
          after it is restored, or restored inside the hidden app; its frame always put back
  Part I  an image as the user: put on the pasteboard (saved first, put back after), pasted into
          Desktop through its own Edit > Paste menu item or Cmd+V posted to its process, or through
          the composer's attach button; and into a terminal session with Ctrl+V (0x16) pushed by
          TIOCSTI, or as an image path typed or pasted

Root runs only a root-owned copy, /usr/local/libexec/nakama-rpl7/rpl7probe.py, that you install
with sudo (`setup` prints the lines), with a Python whose files only root can change. Under sudo,
`tty-push` acts as you and takes root only for the TIOCSTI ioctl itself.

Everything else lives in one throwaway folder, ~/nakama-rpl7-probe (RPL7_PROBE_ROOT overrides it):

    bin/                a copy of this file (the hooks run it) and the compiled rpl7-ax helper
    config/             CLAUDE_CONFIG_DIR for terminal sessions, with the probe's hooks
    play-cli/           the folder terminal sessions run in; holds copies of the test images
    play-desktop/       the folder Desktop sessions run in; .claude/settings.json holds its hooks
    images/             the test images, PNGs made by this script (one colour each)
    capture/            hook records, the live log, notes, plans, pushes, AX output, transcripts
    capture/state/      the helper's saved window frame and saved pasteboard while a case runs,
                        mode 0600; put back and deleted at the end of every case

It never writes to ~/.claude, ~/.claude.json, ~/.nakama or ~/Library/Application Support/Claude.
It reads one file there: the probe Desktop session's own transcript. It never posts to, types into
or presses anything in a session outside the probe folders.

Commands (run from a terminal app, not inside a Claude session):

    setup                       create the folders, hooks and images; compile the AX helper
    cli [--bypass]              start an isolated terminal Claude Code in play-cli
    watch                       follow the live log
    sessions                    list the sessions the hooks have seen, with pid, tty, terminal
    desktop                     list the Desktop sessions the hooks have seen
    target {probe,other} PREFIX name which Desktop session is nakama-probe / nakama-probe-other
    images                      list the test images
    note STEP TEXT              add a timestamped observation
    ax COMMAND [ARGS]           the Accessibility helper on Claude Desktop (see rpl7-ax.swift)
    pb-info | pb-restore        the pasteboard's types (never its contents); put a saved one back
    pb-image NAME               save the pasteboard and put rpl7-NAME.png on it (by-hand baselines)
    tty-plan TARGET (--text T | --paste T | --keys K | --image NAME [--text T]
                    | --paste-path NAME [--text T]) [--with-path NAME] --case LABEL [--expect …]
                                check the gates and write a one-shot plan (valid 120 s); prints
                                the sudo command to run. TARGET is cli or a session id prefix.
                                --image puts the image on the pasteboard now (saved first) and
                                pushes Ctrl+V, then the text and Enter. --paste-path pushes the
                                image's path as a bracketed paste (as a drag and drop does).
                                --with-path NAME replaces {path} in the text with the image's path
    tty-push PLAN [--unprivileged]
                                (under sudo, from the root-owned copy) re-check the plan's text
                                and every gate, push the bytes, drop root, wait for the hook, put
                                the pasteboard back. --unprivileged tries without root
    idle SESSION_ID             (for the helper) "idle", or why not
    hook-seen SESSION_ID TEXT SINCE [--loose-image]
                                (for the helper) the session's UserPromptSubmit with TEXT after SINCE
    image-seen SESSION_ID SINCE (for the helper) a user line with an image in the session's own
                                transcript after SINCE, summarized
    report [cli|desktop|all]    print a redacted timeline: pushes, AX results, transcript lines with
                                their image blocks, hook prompts
    cleanup                     put back a saved pasteboard or window, remove the hooks, sign the
                                isolated login out (only when its keychain item is provably not
                                your normal one)
    purge                       delete the whole folder (after the analysis)
    selftest [--no-swift]       check the gates, encodings, images and plan rules without a
                                session; builds the helper in a temporary folder and runs its own
    hook EVENT                  (the hook command itself; reads the payload on stdin)
"""

import base64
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
import zlib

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
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_SESSION_NAME",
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
PROBE_TITLE = "nakama-probe"
OTHER_TITLE = "nakama-probe-other"
# Ctrl+V: Claude Code's "paste an image from the clipboard" key.
CTRL_V = b"\x16"
# After Ctrl+V or a pasted image path, Claude Code reads the image before the text goes in.
IMAGE_WAIT = 3.0
PATH_WAIT = 2.0
IMAGE_TAG = re.compile(r"\[Image #\d+\]")
# The test images: one solid colour each, with a dark border, so Claude's answer names the image.
IMAGE_SIZE = (160, 120)
COLOURS = {
    "red": (220, 40, 40), "green": (30, 160, 70), "blue": (40, 90, 220), "orange": (245, 140, 20),
    "purple": (140, 60, 190), "yellow": (240, 210, 30), "pink": (240, 110, 180), "teal": (20, 150, 150),
    "brown": (130, 80, 40), "white": (250, 250, 250),
}
IMAGE_NAME = re.compile(r"^[a-z]{2,12}$")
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
ROOT_COPY_DIR = "/usr/local/libexec/nakama-rpl7"
ROOT_COPY = ROOT_COPY_DIR + "/rpl7probe.py"
# Interpreters for the sudo line, best first. /usr/bin/python3 is a stub that runs Xcode's or the
# Command Line Tools' Python; Xcode's sits under /Applications, which the admin group can write.
ROOT_PYTHONS = ["/Library/Developer/CommandLineTools/usr/bin/python3", "/usr/bin/python3"]


def default_root():
    return os.path.realpath(os.path.expanduser(os.environ.get("RPL7_PROBE_ROOT", "~/nakama-rpl7-probe")))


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
        self.script = os.path.join(self.bin, "rpl7probe.py")
        self.ax_core = os.path.join(self.bin, "rpl5core.swift")
        self.ax_main = os.path.join(self.bin, "main.swift")
        self.ax_binary = os.path.join(self.bin, "rpl7-ax")
        self.config = os.path.join(root, "config")
        self.play_cli = os.path.join(root, "play-cli")
        self.play_desktop = os.path.join(root, "play-desktop")
        self.desktop_settings = os.path.join(self.play_desktop, ".claude", "settings.json")
        self.images = os.path.join(root, "images")
        self.capture = os.path.join(root, "capture")
        self.records = os.path.join(self.capture, "records")
        self.plans = os.path.join(self.capture, "plans")
        self.ax = os.path.join(self.capture, "ax")
        self.state = os.path.join(self.capture, "state")
        self.targets = os.path.join(self.capture, "targets.json")
        self.log = os.path.join(self.capture, "events.log")
        self.pushed = os.path.join(self.capture, "pushed.jsonl")
        self.notes = os.path.join(self.capture, "notes.jsonl")
        self.transcripts = os.path.join(self.capture, "transcripts")
        self.closed = os.path.join(self.capture, ".closed")

    def image(self, name):
        return os.path.join(self.images, "rpl7-%s.png" % name)

    def cli_image(self, name):
        """The copy in play-cli, for the path cases: Claude Code reads files there without asking."""
        return os.path.join(self.play_cli, "rpl7-%s.png" % name)


def root_problem(root, home=None):
    home = home or HOME
    if not os.path.basename(root).startswith("nakama-rpl7-probe") or os.path.dirname(root) in ("", os.sep):
        return "%s is not a throwaway folder named nakama-rpl7-probe…" % root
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


# ----------------------------------------------------------------------------------------------
# The test images: made here, nothing downloaded


def png_bytes(width, height, rgb, border=(30, 30, 30), edge=6):
    """A solid-colour PNG with a dark border, written with zlib only (8-bit RGB, no filter)."""
    row_mid = bytes(border) * edge + bytes(rgb) * (width - 2 * edge) + bytes(border) * edge
    row_edge = bytes(border) * width
    raw = b"".join(b"\0" + (row_edge if y < edge or y >= height - edge else row_mid) for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def image_info(data):
    """(format, width, height) of a PNG, JPEG, GIF or WebP, or (None, 0, 0)."""
    if data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) >= 24:
        w, h = struct.unpack(">II", data[16:24])
        return "png", w, h
    if data[:6] in (b"GIF87a", b"GIF89a") and len(data) >= 10:
        w, h = struct.unpack("<HH", data[6:10])
        return "gif", w, h
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return "webp", 0, 0
    if data[:2] == b"\xff\xd8":
        i = 2
        while i + 9 < len(data):
            if data[i] != 0xFF:
                break
            marker, length = data[i + 1], struct.unpack(">H", data[i + 2 : i + 4])[0]
            if marker in (0xC0, 0xC1, 0xC2):
                h, w = struct.unpack(">HH", data[i + 5 : i + 9])
                return "jpeg", w, h
            i += 2 + length
        return "jpeg", 0, 0
    return None, 0, 0


def make_images(p):
    """Writes images/rpl7-COLOUR.png and a copy in play-cli; returns {sha256: colour}."""
    known = {}
    for name, rgb in COLOURS.items():
        data = png_bytes(IMAGE_SIZE[0], IMAGE_SIZE[1], rgb)
        for path in (p.image(name), p.cli_image(name)):
            tmp = path + ".tmp"
            write_private(tmp, data)
            os.replace(tmp, path)
        known[hashlib.sha256(data).hexdigest()] = name
    return known


def known_images():
    """{sha256: colour} of the test images, computed (the same bytes every time)."""
    return {hashlib.sha256(png_bytes(IMAGE_SIZE[0], IMAGE_SIZE[1], rgb)).hexdigest(): name for name, rgb in COLOURS.items()}


def cmd_images(_args):
    p = Paths(default_root())
    require_setup(p)
    for name in COLOURS:
        path = p.image(name)
        try:
            with open(path, "rb") as f:
                data = f.read()
            kind, w, h = image_info(data)
            print("%-7s %s %dx%d %d bytes sha256 %s…  (copy in play-cli: %s)" % (
                name, kind, w, h, len(data), hashlib.sha256(data).hexdigest()[:12], "yes" if os.path.exists(p.cli_image(name)) else "NO"))
        except OSError:
            print("%-7s missing: run `rpl7 setup`" % name)


# ----------------------------------------------------------------------------------------------
# The AX helper: RPL-P5's rpl5-ax.swift without its dispatch, plus rpl7-ax.swift as main.swift

RPL5_DISPATCH = 'if CommandLine.arguments.dropFirst().first == "selftest" { cmdSelftest() }'


def helper_sources(src_dir):
    """(rpl5 core text, rpl7 main text) from the kit's folder; raises ValueError."""
    try:
        with open(os.path.join(src_dir, "rpl5-ax.swift"), encoding="utf-8") as f:
            rpl5 = f.read()
        with open(os.path.join(src_dir, "rpl7-ax.swift"), encoding="utf-8") as f:
            rpl7 = f.read()
    except OSError as err:
        raise ValueError("cannot read the helper sources: %s" % err)
    return strip_dispatch(rpl5), rpl7


def strip_dispatch(rpl5):
    """rpl5-ax.swift up to its command dispatch (the top-level code that must live in main.swift)."""
    at = rpl5.find("\n" + RPL5_DISPATCH)
    if at < 0 or rpl5.count(RPL5_DISPATCH) != 1:
        raise ValueError("rpl5-ax.swift has no single dispatch marker; the kit and RPL-P5's helper are out of step")
    return rpl5[: at + 1]


def build_helper(src_dir, out_dir, optimize=True):
    """Compiles the helper into out_dir/rpl7-ax. (binary, None) or (None, why)."""
    try:
        core, main = helper_sources(src_dir)
    except ValueError as err:
        return None, str(err)
    swiftc = shutil.which("swiftc") or "/usr/bin/swiftc"
    core_path, main_path = os.path.join(out_dir, "rpl5core.swift"), os.path.join(out_dir, "main.swift")
    binary = os.path.join(out_dir, "rpl7-ax")
    for path, text in ((core_path, core), (main_path, main)):
        write_private(path + ".tmp", text.encode("utf-8"))
        os.replace(path + ".tmp", path)
    if os.path.exists(binary):
        os.remove(binary)
    argv = [swiftc, "-swift-version", "5", "-O" if optimize else "-Onone", "-o", binary, core_path, main_path]
    try:
        out = subprocess.run(argv, capture_output=True, text=True, timeout=600)
    except (OSError, subprocess.SubprocessError) as err:
        return None, "swiftc did not run: %s" % err
    if out.returncode != 0 or not os.access(binary, os.X_OK):
        return None, "swiftc failed:\n%s" % (out.stderr or out.stdout)[-3000:]
    return binary, None


def cmd_setup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.exists("/usr/bin/python3"):
        die("/usr/bin/python3 is missing: install the Xcode Command Line Tools first")
    for d in (p.root, p.bin, p.config, p.play_cli, p.play_desktop, p.images, p.capture, p.records, p.plans, p.ax, p.state):
        os.makedirs(d, exist_ok=True)
    for d in (p.root, p.bin, p.capture, p.records, p.plans, p.config, p.ax, p.state):
        os.chmod(d, 0o700)
    if os.path.exists(p.closed):
        os.remove(p.closed)
        print("reopened the capture after a cleanup: run `rpl7 cleanup` again when done")
    shutil.copyfile(os.path.realpath(__file__), p.script)
    os.chmod(p.script, 0o700)
    settings = {"permissions": PERMISSIONS, "hooks": hooks_config(p)}
    write_json_atomic(os.path.join(p.config, "settings.json"), settings)
    os.makedirs(os.path.dirname(p.desktop_settings), exist_ok=True)
    write_json_atomic(p.desktop_settings, settings)
    print("terminal sessions: CLAUDE_CONFIG_DIR=%s, %d hooks, default mode, touch, sleep and ping allowed" % (p.config, len(HOOK_EVENTS)))
    print("Desktop sessions: project hooks in %s" % p.desktop_settings)
    make_images(p)
    print("test images: %d colours, %dx%d PNG, in %s (copies in play-cli)" % (len(COLOURS), IMAGE_SIZE[0], IMAGE_SIZE[1], p.images))
    print("compiling the AX helper (rpl5-ax.swift without its dispatch + rpl7-ax.swift); this takes a minute…")
    binary, why = build_helper(os.path.dirname(os.path.realpath(__file__)), p.bin)
    print("AX helper: %s" % (binary if binary else "NOT BUILT: %s" % why))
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
        print("root-owned copy (terminal cases only): %s. The sudo step runs only that copy. Read the script, then type:" % problem)
        for line in install_lines():
            print("  " + line)
        print("  (sha256 of this kit: %s)" % file_hash(os.path.realpath(__file__)))
    else:
        print("root-owned copy: %s, the same as this kit" % ROOT_COPY)
    python, why = root_python()
    print("Python for the sudo step: %s" % (python or "NONE: %s" % why))
    print("next: run `%s watch` in its own tab" % p.script.replace(HOME, "~"))


def require_setup(p):
    if not os.path.isdir(p.records):
        die("not set up: run `rpl7 setup` first")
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
        return None, "none", "no keychain snapshot (no `rpl7 cli` run yet)"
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
        return None, "unsure", "one new Claude Code item since the first `rpl7 cli`, but not with the name expected for the probe's folder: not touching it%s" % default_note
    if not new:
        return None, "none", "NO new Claude Code item since the first `rpl7 cli`: not signed in, already signed out, or the login went into your default item%s" % default_note
    return None, "unsure", "%d new Claude Code items since the first `rpl7 cli`: cannot tell which is the probe's" % len(new)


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
        for key, name in (("CLAUDE_CODE_HOST_SESSION_ID", "host_id"), ("CLAUDE_CODE_SESSION_NAME", "name")):
            if env.get(key):
                s[name] = env[key]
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
    print("idle" if state == "idle" else "%s: %s" % (state, why))  # the helper wants exactly "idle"
    sys.exit(0 if state == "idle" else 1)


def loose_prompt(text):
    """A prompt with image tags ("[Image #1]") taken out and whitespace collapsed."""
    return " ".join(IMAGE_TAG.sub(" ", text or "").split())


def prompt_seen(records, sid, text, since, loose):
    for r in records:
        payload = r["_payload"]
        if r.get("hook") != "UserPromptSubmit" or payload.get("session_id") != sid or payload.get("agent_id") or r.get("start", 0) <= since:
            continue
        got = payload.get("prompt") or ""
        if got == text or (loose and loose_prompt(got) == loose_prompt(text)):
            return r
    return None


def cmd_hook_seen(args):
    """Delivery as the session reports it: the AX tree of a hidden or minimized Desktop is stale."""
    p = Paths(default_root())
    require_setup(p)
    args = list(args)
    loose = flag(args, "--loose-image")
    if len(args) != 3:
        die("usage: hook-seen SESSION_ID TEXT SINCE [--loose-image]")
    try:
        since = float(args[2])
    except ValueError:
        die("SINCE is epoch seconds")
    seen = prompt_seen(load_records(p), args[0], args[1], since, loose)
    print("seen" if seen else "not seen")
    sys.exit(0 if seen else 1)


# ----------------------------------------------------------------------------------------------
# Images in a session's own transcript


def png_centre(data):
    """The RGB of the centre pixel of an 8-bit, non-interlaced RGB or RGBA PNG, or None. Enough to
    name a test image that was re-encoded on the way (its bytes then differ)."""
    try:
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            return None
        i, idat, head = 8, b"", None
        while i + 8 <= len(data):
            length, kind = struct.unpack(">I", data[i : i + 4])[0], data[i + 4 : i + 8]
            body = data[i + 8 : i + 8 + length]
            if kind == b"IHDR":
                head = struct.unpack(">IIBBBBB", body)
            elif kind == b"IDAT":
                idat += body
            elif kind == b"IEND":
                break
            i += 12 + length
        if not head:
            return None
        w, h, depth, ctype, _, _, interlace = head
        if depth != 8 or ctype not in (2, 6) or interlace != 0 or w * h > 25_000_000:
            return None
        bpp = 3 if ctype == 2 else 4
        raw = zlib.decompress(idat)
        stride = w * bpp
        prev = bytearray(stride)
        cy = h // 2
        for y in range(cy + 1):
            f = raw[y * (stride + 1)]
            line = bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
            for x in range(stride):
                a = line[x - bpp] if x >= bpp else 0
                b = prev[x]
                c = prev[x - bpp] if x >= bpp else 0
                if f == 1:
                    line[x] = (line[x] + a) & 0xFF
                elif f == 2:
                    line[x] = (line[x] + b) & 0xFF
                elif f == 3:
                    line[x] = (line[x] + (a + b) // 2) & 0xFF
                elif f == 4:
                    pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                    line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 0xFF
            prev = line
        cx = (w // 2) * bpp
        return tuple(prev[cx : cx + 3])
    except (struct.error, zlib.error, IndexError, ValueError):
        return None


def nearest_colour(rgb):
    if not rgb:
        return None
    name, dist = min(((n, sum((a - b) ** 2 for a, b in zip(c, rgb))) for n, c in COLOURS.items()), key=lambda x: x[1])
    return name if dist <= 3 * 30 ** 2 else None


def describe_image(source, known):
    """One line about an image block's source: format, size, bytes, which test image it is."""
    if not isinstance(source, dict):
        return "image (no source)"
    if source.get("type") != "base64" or not isinstance(source.get("data"), str):
        return "image source=%s" % source.get("type")
    try:
        data = base64.b64decode(source["data"], validate=False)
    except (ValueError, TypeError):
        return "image (undecodable base64)"
    kind, w, h = image_info(data)
    name = known.get(hashlib.sha256(data).hexdigest())
    match = "exact %s" % name if name else ("re-encoded, looks %s" % nearest_colour(png_centre(data)) if nearest_colour(png_centre(data)) else "unknown")
    return "image %s %s %dx%d %d bytes test-image=%s" % (source.get("media_type"), kind, w, h, len(data), match)


def line_images(line, known):
    """[(where, summary)] for the image blocks of one transcript line: where is "user" (pasted or
    attached in the prompt) or "tool-result" (a tool, such as Read, returned it)."""
    out = []
    if not isinstance(line, dict) or line.get("type") != "user":
        return out
    content = (line.get("message") or {}).get("content")
    if not isinstance(content, list):
        return out
    for block in content:
        if not isinstance(block, dict):
            continue
        if block.get("type") == "image":
            out.append(("user", describe_image(block.get("source"), known)))
        elif block.get("type") == "tool_result" and isinstance(block.get("content"), list):
            for inner in block["content"]:
                if isinstance(inner, dict) and inner.get("type") == "image":
                    out.append(("tool-result", describe_image(inner.get("source"), known)))
    return out


def transcript_problem(p, s, targets, real_claude=None):
    """None when this session's transcript is one the kit may read: a terminal session's, inside
    the probe's own config; or the probe Desktop session's own, under ~/.claude/projects."""
    real_claude = os.path.realpath(real_claude or REAL_CLAUDE_DIR)
    path = s.get("transcript_path") if s else None
    if not path:
        return "no transcript path in the session's hooks"
    if os.path.basename(path) != s["session_id"] + ".jsonl":
        return "the transcript path is not named after the session"
    real = os.path.realpath(path)
    if s.get("launcher") == "cli":
        if not real.startswith(os.path.realpath(p.config) + os.sep):
            return "a terminal session's transcript outside the probe's config"
        return None
    if s.get("launcher") == "desktop":
        if targets.get("probe_session_id") != s["session_id"]:
            return "only the probe Desktop session's own transcript is read (rpl7 target probe …)"
        if not real.startswith(os.path.join(real_claude, "projects") + os.sep):
            return "the Desktop transcript is not under ~/.claude/projects"
        cwd = os.path.realpath(str(s.get("cwd", "")))
        if cwd != os.path.realpath(p.play_desktop) and not cwd.startswith(os.path.realpath(p.play_desktop) + os.sep):
            return "not a session in the probe's play-desktop folder"
        return None
    return "not a probe session"


def transcript_images(path, since, known):
    """[(time, where, summary)] for image blocks on user lines after `since`."""
    out = []
    try:
        f = open(path, encoding="utf-8", errors="replace")
    except OSError:
        return out
    with f:
        for raw in f:
            if '"image"' not in raw:
                continue
            try:
                line = json.loads(raw)
            except ValueError:
                continue
            t = parse_time(line.get("timestamp")) if isinstance(line, dict) else None
            if t is None or t <= since:
                continue
            out += [(t, where, text) for where, text in line_images(line, known)]
    return out


def image_matches(summary, expected):
    """A summary names the expected test image (exactly, or re-encoded with its colour)."""
    if expected is None:
        return "test-image=exact " in summary or "test-image=re-encoded, looks " in summary
    return summary.endswith("test-image=exact %s" % expected) or summary.endswith("test-image=re-encoded, looks %s" % expected)


def images_seen(p, sid, since, expected=None):
    """(exit code, text) for image-seen: 0 only when a user line after `since` carries the expected
    test image (any test image when none is named). Another image is reported as a mismatch."""
    s = next((x for x in sessions(p) if x["session_id"] == sid), None)
    problem = transcript_problem(p, s, read_json(p.targets, {}))
    if problem:
        return 2, "refused: %s" % problem
    found = transcript_images(s["transcript_path"], since, known_images())
    if not found:
        return 1, "no image block after the send"
    text = "; ".join("%s %s" % (where, summary) for _, where, summary in found)
    if any(where == "user" and image_matches(summary, expected) for _, where, summary in found):
        return 0, text
    if any(where == "user" for _, where, _ in found):
        return 1, "MISMATCH: an image arrived, but not the test image%s: %s" % (" %s" % expected if expected else "", text)
    return 1, text


def cmd_image_seen(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) not in (2, 3) or (len(args) == 3 and image_name_problem(args[2])):
        die("usage: image-seen SESSION_ID SINCE [COLOUR]")
    try:
        since = float(args[1])
    except ValueError:
        die("SINCE is epoch seconds")
    code, text = images_seen(p, args[0], since, args[2] if len(args) == 3 else None)
    print(text)
    sys.exit(code)


# ----------------------------------------------------------------------------------------------
# Desktop sessions and the AX helper


def desktop_sessions(p):
    play = os.path.realpath(p.play_desktop)
    return [s for s in sessions(p) if s.get("launcher") == "desktop"
            and (os.path.realpath(str(s.get("cwd", ""))) == play or os.path.realpath(str(s.get("cwd", ""))).startswith(play + os.sep))]


def cmd_desktop(_args):
    p = Paths(default_root())
    require_setup(p)
    targets = read_json(p.targets, {})
    rows = desktop_sessions(p)
    if not rows:
        print("no Desktop sessions seen in %s yet: start one there and type Say hi" % p.play_desktop)
    for s in rows:
        role = [k for k, v in targets.items() if k in ("probe", "other") and v == s.get("host_id") and targets.get(k + "_session_id") == s["session_id"]]
        state = "ended" if s.get("ended") else ("superseded" if desktop_superseded(s, rows) else "live")
        print("%s  %-24s %-18s first %s  name %-20s %s%s" % (
            s["session_id"][:8], s.get("host_id", "no host id"), s.get("permission_mode", "?"), clock(s["first"]),
            json.dumps(s.get("name")), state, ("  <- " + role[0]) if role else ""))


def cmd_target(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 2 or args[0] not in ("probe", "other"):
        die("usage: target {probe,other} SESSION_ID_PREFIX (from `rpl7 desktop`)")
    rows = desktop_sessions(p)
    match = [s for s in rows if (s["session_id"].startswith(args[1]) or str(s.get("host_id", "")).startswith(args[1]))
             and not s.get("ended") and not desktop_superseded(s, rows)]
    if len(match) != 1 or not match[0].get("host_id", "").startswith("local_"):
        die("need exactly one live Desktop probe session with a local_… host id matching %s (ended and superseded ones are never targets)" % args[1])
    targets = read_json(p.targets, {})
    if any(v == match[0]["host_id"] for k, v in targets.items() if k != args[0]):
        die("that session is already the %s session" % ("other" if args[0] == "probe" else "probe"))
    targets[args[0]] = match[0]["host_id"]
    targets[args[0] + "_session_id"] = match[0]["session_id"]
    write_json_atomic(p.targets, targets)
    print("%s session (%s): %s" % (args[0], PROBE_TITLE if args[0] == "probe" else OTHER_TITLE, match[0]["host_id"]))


AX_NEEDS_PROBE = ("locate", "restore-send", "attachments", "send-image", "attach-panel")


def desktop_superseded(s, rows):
    """Why a Desktop session is no longer the live one, or None: a newer session started under the
    same Desktop session (same local_ id, as after /clear) or on the same process (RPL-P6's rule).
    Its hooks would then say idle forever, whatever the live session does."""
    start = s.get("started", s["first"])
    for o in rows:
        if o is s or o.get("started", o["first"]) <= start:
            continue
        if s.get("host_id") and o.get("host_id") == s.get("host_id"):
            return "a newer session started under the same Desktop session (%s): run `rpl7 desktop` and `rpl7 target` again" % o["session_id"][:8]
        if s.get("claude_pid") and str(o.get("claude_pid")) == str(s.get("claude_pid")):
            return "a newer session started on the same process (%s): run `rpl7 desktop` and `rpl7 target` again" % o["session_id"][:8]
    return None


def desktop_target_problem(p, targets, rows=None):
    """None when the recorded probe session is still the live session of its Desktop session."""
    rows = desktop_sessions(p) if rows is None else rows
    sid = targets.get("probe_session_id")
    s = next((x for x in rows if x["session_id"] == sid), None)
    if s is None:
        return "the probe session is no longer in the hooks"
    if s.get("ended"):
        return "the probe session ended"
    return desktop_superseded(s, rows)


def ax_stale(p):
    """Why the helper in bin/ is not built from this kit's sources, or None."""
    try:
        core, main = helper_sources(os.path.dirname(os.path.realpath(__file__)))
    except ValueError as err:
        return str(err)
    for path, text in ((p.ax_core, core), (p.ax_main, main)):
        try:
            with open(path, encoding="utf-8") as f:
                if f.read() != text:
                    return "the AX helper in bin/ is older than the kit's Swift sources"
        except OSError:
            return "the AX helper is not built"
    if not os.access(p.ax_binary, os.X_OK):
        return "the AX helper is not built"
    return None


def helper_argv(p, args):
    targets = read_json(p.targets, {})
    argv = [p.ax_binary] + list(args) + ["--title", PROBE_TITLE, "--other-title", OTHER_TITLE, "--out-dir", p.ax,
                                         "--state-dir", p.state, "--images-dir", p.images, "--idle-script", p.script]
    if targets.get("probe"):
        argv += ["--probe-id", targets["probe"], "--probe-session", targets.get("probe_session_id", "")]
    if targets.get("other"):
        argv += ["--other-id", targets["other"]]
    return argv


class Terminated(Exception):
    pass


def raise_terminated(_signum, _frame):
    raise Terminated()


def run_helper(p, args, label=None, stream=True):
    """Runs the helper, streams and keeps its output, logs its RESULT line. Returns (code, text).
    Ctrl+C or SIGTERM: the helper ignores both while it holds the window, the pasteboard or a panel,
    and puts them back itself; this waits for it to finish instead of leaving it behind."""
    stale = ax_stale(p)
    if stale:
        die("%s: run `rpl7 setup` again to rebuild it (it keeps the capture)" % stale)
    t = now()
    label = label or args[0]
    log_event(p, t, "ax", "AX %s" % " ".join(shlex.quote(a) for a in args))
    old_term = signal.signal(signal.SIGTERM, raise_terminated)
    # stdin and stderr stay the terminal's, for the helper's y/N.
    proc = subprocess.Popen(helper_argv(p, args), stdout=subprocess.PIPE, text=True)
    lines = []
    interrupted = None

    def pump():
        for line in proc.stdout:
            if stream:
                sys.stdout.write(line)
                sys.stdout.flush()
            lines.append(line)

    try:
        pump()
    except (KeyboardInterrupt, Terminated) as err:
        interrupted = "Ctrl+C" if isinstance(err, KeyboardInterrupt) else "SIGTERM"
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        print("\n%s: waiting for the helper to put the window, the pasteboard and any panel back…" % interrupted, flush=True)
        pump()
    code = proc.wait()
    signal.signal(signal.SIGTERM, old_term)
    text = "".join(lines)
    if interrupted:
        note = "RESULT %s interrupted=%s helper-exit=%d saved-pasteboard-waiting=%s saved-window-waiting=%s" % (
            label, interrupted, code, pasteboard_waiting(p), os.path.exists(os.path.join(p.state, "window.json")))
        print(note)
        if pasteboard_waiting(p) or os.path.exists(os.path.join(p.state, "window.json")):
            print("something is still saved: run `rpl7 ax recover`")
        print("text or an image may sit in Desktop's composer: check it in Desktop and remove it by hand")
        text += note + "\n"
    path = os.path.join(p.ax, "%s-%s.txt" % (datetime.datetime.fromtimestamp(t).strftime("%Y%m%d-%H%M%S"), safe_name(label)))
    write_private(path, text.encode("utf-8"))
    last = [ln for ln in text.splitlines() if ln.startswith("RESULT")][-1:] or ["(no RESULT line: see the message above)"]
    log_event(p, now(), "ax", "AX %s exit %d: %s" % (label, code, short(last[0], 200)))
    for ln in text.splitlines():
        if ln.startswith(("CLEANUP", "WINDOW NOT BACK")):
            log_event(p, now(), "ax", short(ln, 200))
    return code, text


def cmd_ax(args):
    p = Paths(default_root())
    require_setup(p)
    if not args:
        die("usage: ax {check,dump,locate,frame,restore-send,attachments,send-image,attach-panel,recover,ax-off,selftest} [ARGS]")
    if args[0].startswith("pb-"):
        die("use `rpl7 pb-info`, `rpl7 pb-restore` or `rpl7 pb-image NAME`")
    if args[0] in ("selftest", "selftest-rpl5"):
        stale = ax_stale(p)
        if stale:
            die("%s: run `rpl7 setup` again" % stale)
        sys.exit(subprocess.run([p.ax_binary, args[0]]).returncode)
    targets = read_json(p.targets, {})
    if args[0] in AX_NEEDS_PROBE:
        if not targets.get("probe"):
            die("name the probe session first: `rpl7 desktop`, then `rpl7 target probe PREFIX`")
        problem = desktop_target_problem(p, targets)
        if problem:
            die("refused: %s" % problem, 1)
    code, _ = run_helper(p, args)
    sys.exit(code)


def pasteboard_waiting(p):
    return os.path.exists(os.path.join(p.state, "pasteboard.plist"))


def cmd_pb_info(_args):
    p = Paths(default_root())
    require_setup(p)
    sys.exit(run_helper(p, ["pb-info"])[0])


def cmd_pb_restore(args):
    p = Paths(default_root())
    require_setup(p)
    if any(a not in ("--force", "--discard") for a in args) or len(args) > 1:
        die("usage: pb-restore [--force | --discard]: --force puts the saved pasteboard back over a newer copy, --discard deletes it")
    sys.exit(run_helper(p, ["pb-restore"] + list(args))[0])


def cmd_pb_image(args):
    """By-hand baselines: save the pasteboard and put a test image on it. `pb-restore` puts it back."""
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 1 or args[0] not in COLOURS:
        die("usage: pb-image NAME, a colour from `rpl7 images`")
    code, _ = run_helper(p, ["pb-save-set", p.image(args[0])], label="pb-image")
    if code == 0:
        print("the image is on the pasteboard; your pasteboard is saved. Run `rpl7 pb-restore` when done with it")
    sys.exit(code)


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
# TIOCSTI (RPL-P6's route for terminal sessions)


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


def encode_image(text):
    """Ctrl+V (Claude Code reads the image from the pasteboard), then the text, then Enter."""
    after = encode_text(text)[0] if text else b""
    return CTRL_V, after, b"\r", text


def encode_path(path, text):
    """The image's path as a bracketed paste (what a terminal sends for a dropped file), then a
    space and the text, then Enter."""
    problem = text_problem(path, False)
    if problem:
        raise ValueError("the image path: %s" % problem)
    after = (" " + encode_text(text)[0].decode("utf-8")).encode("utf-8") if text else b""
    return PASTE_START + path.encode("utf-8") + PASTE_END, after, b"\r", text


def image_name_problem(name):
    if not isinstance(name, str) or not IMAGE_NAME.match(name) or name not in COLOURS:
        return "an image name is a colour from `rpl7 images`"
    return None


def pb_save_set(p, name):
    """As the user, at plan time: save the pasteboard and put the image on it. ({sha, count}, None)
    or (None, why)."""
    stale = ax_stale(p)
    if stale:
        return None, "%s: run `rpl7 setup` again" % stale
    try:
        out = subprocess.run([p.ax_binary, "pb-save-set", p.image(name), "--state-dir", p.state, "--images-dir", p.images],
                             capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError) as err:
        return None, "the helper did not run: %s" % err
    m = re.search(r"^RESULT pb-save-set change-count=(\d+) sha=([0-9a-f]{64})", out.stdout, re.M)
    if out.returncode != 0 or not m:
        return None, "the pasteboard was not set: %s" % short((out.stdout + out.stderr).strip(), 200)
    return {"count": int(m.group(1)), "sha": m.group(2)}, None


def helper_pb(p, command, *extra):
    """pb-check or pb-restore through the helper, as the user. (exit code, RESULT text)."""
    try:
        out = run_cmd([p.ax_binary, command] + list(extra) + ["--state-dir", p.state], capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError) as err:
        return 2, "the helper did not run: %s" % err
    m = re.search(r"^RESULT %s (.*)$" % re.escape(command), out.stdout, re.M)
    return out.returncode, (m.group(1) if m else short((out.stdout + out.stderr).strip(), 200) or "no answer")


def cmd_tty_plan(args):
    p = Paths(default_root())
    require_setup(p)
    args = list(args)
    case = option(args, "--case")
    expect = option(args, "--expect", "idle")
    text, paste, keys = option(args, "--text"), option(args, "--paste"), option(args, "--keys")
    image, paste_path, with_path = option(args, "--image"), option(args, "--paste-path"), option(args, "--with-path")
    usage = ('usage: tty-plan {cli,SESSION_ID_PREFIX} (--text "yes" | --paste "one\\ntwo" | --keys 2,enter | --image NAME [--text T]\n'
             '       | --paste-path NAME [--text T]) [--with-path NAME] --case LABEL [--expect idle|question]')
    if not case or not re.match(r"^[A-Za-z0-9-]{1,20}$", case) or len(args) != 1 or expect not in ("idle", "question"):
        die(usage)
    if image is not None or paste_path is not None:
        if (image is not None and paste_path is not None) or paste is not None or keys is not None or with_path is not None:
            die(usage)
        kind = "image" if image is not None else "path"
        name = image if image is not None else paste_path
    else:
        if sum(x is not None for x in (text, paste, keys)) != 1:
            die(usage)
        kind = "keys" if keys is not None else "paste" if paste is not None else "text"
        name = with_path
    if name is not None and image_name_problem(name):
        die("refused: %s" % image_name_problem(name), 1)
    if keys is not None and expect != "question":
        die("--keys is for answering an open AskUserQuestion: add --expect question")
    if keys is None and expect == "question":
        die("--expect question takes --keys")
    template = paste if kind == "paste" else text if kind == "text" else None
    if with_path is not None:
        if kind not in ("text", "paste") or "{path}" not in template:
            die("--with-path NAME puts the image's path where {path} is in --text or --paste")
    display = (template.replace("{path}", p.cli_image(with_path)) if with_path else template) if template is not None else (keys if kind == "keys" else (text or ""))
    try:
        if kind == "image":
            body, after, enter, expected = encode_image(display)
        elif kind == "path":
            body, after, enter, expected = encode_path(p.cli_image(name), display)
        else:
            body, enter, expected = encode_keys(keys) if kind == "keys" else encode_paste(display) if kind == "paste" else encode_text(display)
            after = b""
    except ValueError as err:
        die("refused: %s" % err, 1)
    if name is not None and not os.path.exists(p.cli_image(name)):
        die("refused: no %s: run `rpl7 setup`" % p.cli_image(name), 1)
    records = load_records(p)
    s, problem = find_target(p, args[0], records)
    if problem:
        log_event(p, now(), "cli -", "PLAN %s refused: %s" % (case, problem.split("\n")[0]))
        die("refused: " + problem, 1)
    problem = gate(p, s, expect, os.getuid(), records)
    info = proc_info(s["claude_pid"])
    if not problem and info and info["tty"] == own_tty():
        problem = "the target is this terminal: run Control in another tab"
    if not problem and kind == "image" and pasteboard_waiting(p):
        problem = "a saved pasteboard is waiting: run `rpl7 pb-restore` first"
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
    pb = None
    if kind == "image":
        pb, why = pb_save_set(p, name)
        if why:
            log_event(p, now(), "cli %s" % s["session_id"][:8], "PLAN %s refused: %s" % (case, why))
            die("refused: %s" % why, 1)
    plan = {
        "id": plan_id, "created": now(), "case": case, "expect": expect, "session_id": s["session_id"],
        "claude_pid": s["claude_pid"], "tty": info["tty"], "terminal": terminal_app(s["claude_pid"]),
        "body": body.hex(), "after": after.hex(), "enter": enter.hex(), "expected_prompt": expected,
        "kind": kind, "display": display, "image": name if kind in ("image", "path") else None,
        "with_path": with_path, "template": template if with_path else None, "pb": pb,
    }
    try:
        write_json_atomic(os.path.join(p.plans, plan_id + ".json"), plan)
    except (KeyboardInterrupt, OSError) as err:
        if pb:
            print("your pasteboard: %s" % helper_pb(p, "pb-restore")[1])
        die("refused: the plan was not written (%s)" % (err if isinstance(err, OSError) else "Ctrl+C"), 1)
    shown = json.dumps(display, ensure_ascii=False) + (" with image %s" % name if name else "")
    log_event(p, now(), "cli %s" % s["session_id"][:8], "PLAN %s %s %s on %s in %s (valid %d s)" % (
        case, kind, shown, info["tty"], plan["terminal"], PLAN_TTL))
    print("plan %s: %s %s into session %s, pid %s, %s in %s. Gates passed: %s, claude in the foreground." % (
        plan_id, kind, shown, s["session_id"][:8], s["claude_pid"], info["tty"], plan["terminal"], expect))
    if pb:
        print("the image is on the pasteboard now (yours is saved). tty-push puts yours back; if you do not run it, run `rpl7 pb-restore`")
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


def plan_payload(plan, p):
    """The push rebuilt from the plan's kind, text and image name with the same encoders and limits
    as tty-plan (the image path recomputed from the user's probe folder). The plan's stored bytes
    must equal them, and `expect` must be the one its kind needs. Raises ValueError. Returns a dict:
    body, after, enter, expected, expect, wait, path, image."""
    kind, display, expect = plan.get("kind"), plan.get("display"), plan.get("expect")
    if not isinstance(display, str):
        raise ValueError("the plan has no text")
    name, with_path, path = plan.get("image"), plan.get("with_path"), None
    if kind in ("image", "path"):
        if image_name_problem(name):
            raise ValueError("the plan's image: %s" % image_name_problem(name))
        if with_path is not None:
            raise ValueError("an image plan takes no --with-path")
    elif name is not None:
        raise ValueError("a %s plan has no image" % kind)
    if with_path is not None:
        if kind not in ("text", "paste") or image_name_problem(with_path):
            raise ValueError("the plan's --with-path does not hold")
        template = plan.get("template")
        if not isinstance(template, str) or "{path}" not in template or template.replace("{path}", p.cli_image(with_path)) != display:
            raise ValueError("the plan's text is not its template with the image's path")
        path = p.cli_image(with_path)
    after, wait = b"", 0.0
    if kind == "text":
        body, enter, expected = encode_text(display)
    elif kind == "paste":
        body, enter, expected = encode_paste(display)
    elif kind == "keys":
        body, enter, expected = encode_keys(display)
    elif kind == "image":
        body, after, enter, expected = encode_image(display)
        wait = IMAGE_WAIT
        pb = plan.get("pb")
        if not isinstance(pb, dict) or not isinstance(pb.get("count"), int) or not re.match(r"^[0-9a-f]{64}$", str(pb.get("sha"))):
            raise ValueError("the plan has no pasteboard check")
    elif kind == "path":
        path = p.cli_image(name)
        body, after, enter, expected = encode_path(path, display)
        wait = PATH_WAIT
    else:
        raise ValueError("unknown plan kind %r" % kind)
    needs = "question" if kind == "keys" else "idle"
    if expect != needs:
        raise ValueError("a %s push needs expect %s, the plan says %r" % (kind, needs, expect))
    if plan.get("body") != body.hex() or plan.get("enter") != enter.hex() or (plan.get("after") or "") != after.hex():
        raise ValueError("the plan's bytes are not its text's")
    return {"body": body, "after": after, "enter": enter, "expected": expected, "expect": needs, "wait": wait, "path": path, "image": name}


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


def prompt_verdict(got, expected, path=None):
    """How a submitted prompt compares with the text pushed: exact, the same with an image tag
    added (or the image path turned into one), the same with the image path left as text."""
    if got.strip() == expected.strip():
        return "prompt-exact"
    without = expected.replace(path, " ") if path else expected
    if IMAGE_TAG.search(got):
        if loose_prompt(got) == loose_prompt(expected):
            return "prompt-with-image-tag %s" % json.dumps(short(got, 60), ensure_ascii=False)
        if path and loose_prompt(got) == loose_prompt(without):
            return "prompt-path-became-image-tag %s" % json.dumps(short(got, 60), ensure_ascii=False)
    if path and path in got and loose_prompt(got.replace(path, " ")) == loose_prompt(without):
        return "prompt-with-path"
    return "prompt-different %s" % json.dumps(short(got, 60), ensure_ascii=False)


def hook_verdict(plan, hook, payload, expected_prompt, expected_answer, path=None):
    """What one hook says about the push, or None when it is not the push's hook."""
    if plan["expect"] == "idle" and hook == "UserPromptSubmit":
        return prompt_verdict(payload.get("prompt") or "", expected_prompt, path)
    if plan["expect"] == "question" and hook == "PostToolUse" and payload.get("tool_name") == QUESTION_TOOL:
        answers = question_answers(payload)
        shown = json.dumps(answers, ensure_ascii=False)
        if expected_answer is None:
            return "answered-unchecked %s" % shown
        if answers == [expected_answer]:
            return "answered %s" % shown
        return "answered-other %s (expected %s)" % (shown, json.dumps([expected_answer], ensure_ascii=False))
    return None


def confirm(p, plan, since, expected_prompt, expected_answer, path=None):
    """Delivery as the session reports it: the UserPromptSubmit with the text (outer whitespace
    aside, image tags noted), or for a question the AskUserQuestion's PostToolUse, checked against
    the option the key picks when that is knowable."""
    end = now() + CONFIRM_WAIT
    while now() < end:
        for r in load_records(p):
            payload = r["_payload"]
            if payload.get("session_id") != plan["session_id"] or payload.get("agent_id") or r.get("start", 0) <= since:
                continue
            verdict = hook_verdict(plan, r["hook"], payload, expected_prompt, expected_answer, path)
            if verdict:
                return verdict
        time.sleep(0.25)
    return "nothing within %d s" % CONFIRM_WAIT


def new_image_files(root, since):
    """Image files written under `root` (the probe's config) after `since`: a sign that Claude Code
    took the pasted image in. Names only, counted."""
    n = 0
    for dirpath, _dirs, files in os.walk(root):
        for name in files:
            if name.lower().endswith((".png", ".jpg", ".jpeg", ".gif", ".webp")):
                try:
                    if os.lstat(os.path.join(dirpath, name)).st_mtime >= since:
                        n += 1
                except OSError:
                    pass
    return n


def sudo_line(plan_id):
    python, problem = root_python()
    if problem:
        return None, "no Python whose files only root can change: %s" % problem
    return "sudo %s -I %s tty-push %s" % (python, ROOT_COPY, plan_id), None


PB_HINT = "if this was an --image plan, your pasteboard may still hold the test image: run `rpl7 pb-restore` (as yourself, without sudo)"


def push_refused(state, why, code=1):
    """Every refusal of tty-push before the plan is claimed: drop root, then put back a pasteboard
    an --image plan left (as the user, only from the user's own checked folder), or say how to."""
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    p, uid = state.get("p"), state.get("uid")
    if uid is not None:
        drop_root(uid, state["gid"])
    if p is None or not state.get("trusted") or os.getuid() == 0 or os.geteuid() == 0:
        print(PB_HINT)  # never run anything from a folder that failed its checks, never as root
    else:
        plan = state.get("plan")
        if pasteboard_waiting(p):
            if (not isinstance(plan, dict) or plan.get("kind") == "image") and os.access(p.ax_binary, os.X_OK):
                print("your pasteboard: %s" % helper_pb(p, "pb-restore")[1])
            else:
                print("a saved pasteboard is waiting: run `rpl7 pb-restore` when you are done with it")
        try:
            label = state.get("label", "?")
            log_event(p, now(), "cli -", "PLAN %s refused at push: %s" % (label, why))
        except OSError:
            pass
    die("refused: " + why, code)


def cmd_tty_push(args):
    state = {}
    signal.signal(signal.SIGTERM, raise_terminated)
    try:
        tty_push(args, state)
    except (KeyboardInterrupt, Terminated) as err:
        push_refused(state, "interrupted (%s) before anything was pushed" % ("Ctrl+C" if isinstance(err, KeyboardInterrupt) else "SIGTERM"))


def tty_push(args, state):
    args = list(args)
    unprivileged = flag(args, "--unprivileged")
    if len(args) != 1:
        die("usage: sudo PYTHON -I %s tty-push PLAN, as tty-plan prints it (or tty-push PLAN --unprivileged, without sudo)" % ROOT_COPY)
    state["label"] = args[0] if re.match(r"^[a-z0-9-]{1,40}$", args[0]) else "?"
    if unprivileged:
        if os.geteuid() == 0 or os.getuid() == 0:
            die("--unprivileged is for running without sudo")
        uid, gid = os.getuid(), os.getgid()
        p = Paths(default_root())
        state.update(p=p, trusted=root_problem(p.root) is None)
    else:
        if os.geteuid() != 0 or not os.environ.get("SUDO_UID"):
            die("tty-push needs root: run the sudo command tty-plan printed (or add --unprivileged to see it refused)")
        problem = root_code_problem()
        if problem:
            push_refused(state, "refusing to run as root: %s. Root runs only the root-owned copy %s with a root-owned Python, "
                         "as tty-plan prints it; `rpl7 setup` shows how to install it" % (problem, ROOT_COPY), 2)
        uid, gid = int(os.environ["SUDO_UID"]), int(os.environ.get("SUDO_GID", "20"))
        if uid == 0:
            push_refused(state, "run sudo from your own account, not from root", 2)
        user_home = os.path.realpath(pwd.getpwuid(uid).pw_dir)
        become_user(uid, gid)  # from here on root only for the TIOCSTI ioctl itself
        p = Paths(os.path.join(user_home, "nakama-rpl7-probe"))
        state.update(uid=uid, gid=gid, p=p)
        if root_problem(p.root, user_home):
            push_refused(state, root_problem(p.root, user_home), 2)
        for path in (p.root, p.capture, p.plans, p.records, p.state):
            try:
                st = os.lstat(path)
            except OSError:
                push_refused(state, "%s is missing: run `rpl7 setup`" % path, 2)
            if st.st_uid != uid or not stat.S_ISDIR(st.st_mode):
                push_refused(state, "%s is not your own folder" % path, 2)
        state["trusted"] = True
    state.update(uid=uid, gid=gid)
    if not os.path.isdir(p.records) or os.path.exists(p.closed):
        push_refused(state, "not set up, or cleanup already ran: run `rpl7 setup`", 2)
    plan, problem = plan_problem(p, args[0], uid)
    state["plan"] = plan
    payload = None
    if not problem:
        try:
            payload = plan_payload(plan, p)
        except ValueError as err:
            problem = "the plan does not hold: %s" % err
    if not problem and not claim_plan(p, plan["id"]):
        problem = "plan already used"
    if problem:
        push_refused(state, problem)
    body, after, enter, expect = payload["body"], payload["after"], payload["enter"], payload["expect"]
    expected_prompt = payload["expected"]
    total = len(body) + len(after) + len(enter)
    who = "cli %s" % str(plan.get("session_id"))[:8]
    records = load_records(p)
    s = next((x for x in sessions(p, records) if x["session_id"] == plan.get("session_id")), None)
    extra = {}
    stage = {"pushed": 0, "done": False}

    def put_back():
        """The user's pasteboard, after an image push or a refusal (as the user, root dropped)."""
        if plan["kind"] == "image":
            extra["pb_restore"] = helper_pb(p, "pb-restore")[1]

    def fail(why, pushed=0):
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        drop_root(uid, gid)
        put_back()
        if pushed:
            why = "%s; %d of %d bytes were pushed and may sit in the session's input line: clear it by hand" % (why, pushed, total)
        entry = {"t": now(), "case": plan.get("case"), "plan": plan["id"], "session_id": plan.get("session_id"), "kind": plan["kind"],
                 "display": plan["display"], "image": payload["image"], "root": not unprivileged, "refused": why, "pushed_bytes": pushed}
        entry.update(extra)
        append_line(p.pushed, json.dumps(entry, ensure_ascii=False))
        log_event(p, now(), who, "PUSH %s refused: %s" % (plan.get("case"), why))
        print("RESULT tty-push case=%s refused=%s pushed-bytes=%d%s" % (plan.get("case"), json.dumps(why), pushed,
              "".join(" %s=%s" % (k.replace("_", "-"), json.dumps(v)) for k, v in extra.items())))
        sys.exit(1)

    try:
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
        if plan["kind"] == "image":
            # The pasteboard must still hold the plan's image and nothing copied since: Ctrl+V would
            # paste whatever is there. A helper that cannot read it (no GUI session under sudo) is
            # noted and the push goes on: Claude Code's own read is then the check.
            code, verdict = helper_pb(p, "pb-check", plan["pb"]["sha"], str(plan["pb"]["count"]))
            extra["pb_check"] = verdict if code in (0, 1) else "unavailable (%s)" % verdict
            if code == 1:
                fail("the pasteboard changed since the plan (something else was copied): not pasting it")
            if code != 0:
                fail("the pasteboard could not be checked (%s): not pasting what might be on it" % verdict)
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
            stage["pushed"] += len(data)

        t0 = now()
        pushed, why = push_bytes(fd, body, recheck, inject)
        if not why and payload["wait"]:
            # Ctrl+V or the pasted path: give Claude Code time to read the image before the text.
            why = wait_drained(fd, 5)
            end = now() + payload["wait"]
            while not why and now() < end:
                time.sleep(0.25)
            extra["image_files_written"] = new_image_files(p.config, t0 - 1) if not why else None
        if not why and after:
            why = recheck() or wait_drained(fd, 5)
            if not why:
                n, why = push_bytes(fd, after, recheck, inject)
                pushed += n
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
        stage["done"] = True
    except (KeyboardInterrupt, Terminated) as err:
        which = "Ctrl+C" if isinstance(err, KeyboardInterrupt) else "SIGTERM"
        fail("interrupted (%s) during the push" % which, stage["pushed"])
    drop_root(uid, gid)
    front_after = frontmost()
    entry = {"t": t0, "case": plan.get("case"), "plan": plan["id"], "session_id": plan["session_id"], "kind": plan["kind"],
             "display": plan["display"], "image": payload["image"], "with_path": plan.get("with_path"), "root": not unprivileged,
             "tty": plan["tty"], "terminal": plan.get("terminal"), "pushed_bytes": pushed, "push_ms": int((t1 - t0) * 1000),
             "front_before": front_before, "front_after": front_after}
    shown = json.dumps(plan["display"], ensure_ascii=False) + (" image %s" % payload["image"] if payload["image"] else "")
    log_event(p, t0, who, "PUSH %s %s %s into %s (%s), %d bytes in %d ms; front %s -> %s" % (
        plan.get("case"), plan["kind"], shown, plan["tty"], plan.get("terminal"), pushed, entry["push_ms"], front_before, front_after))
    print("pushed %d bytes into %s in %d ms; waiting up to %d s for the session's hook" % (pushed, plan["tty"], entry["push_ms"], CONFIRM_WAIT))
    try:
        entry["hook"] = confirm(p, plan, t0 - 0.5, expected_prompt, expected_answer, payload["path"])
    except (KeyboardInterrupt, Terminated):
        entry["hook"] = "interrupted while waiting for the hook (the push itself completed)"
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    if (payload["image"] or plan.get("with_path")) and not entry["hook"].startswith("interrupted"):
        # The session's own transcript: an image block on the prompt (pasted or attached), or one a
        # tool such as Read returned (the path left as text and read).
        code, text = 1, "not checked (no hook)"
        if entry["hook"].startswith("prompt-"):
            deadline = now() + 20
            while True:
                code, text = images_seen(p, plan["session_id"], t0 - 0.5, payload["image"] or plan.get("with_path"))
                if code == 0 or now() > deadline:
                    break
                time.sleep(0.5)
        entry["image_in_transcript"] = text
    put_back()
    entry.update(extra)
    entry["front_end"] = frontmost()
    append_line(p.pushed, json.dumps(entry, ensure_ascii=False))
    log_event(p, now(), who, "PUSH %s hook: %s%s" % (plan.get("case"), entry["hook"],
              "; transcript: %s" % entry["image_in_transcript"] if "image_in_transcript" in entry else ""))
    print("RESULT tty-push case=%s root=%s hook=%s bytes=%d ms=%d front-before=%s front-after=%s front-end=%s terminal=%s%s" % (
        plan.get("case"), not unprivileged, entry["hook"], pushed, entry["push_ms"], json.dumps(front_before),
        json.dumps(front_after), json.dumps(entry["front_end"]), json.dumps(plan.get("terminal")),
        "".join(" %s=%s" % (k.replace("_", "-"), json.dumps(entry[k], ensure_ascii=False))
                for k in ("image_files_written", "image_in_transcript", "pb_check", "pb_restore") if k in entry)))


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


def transcript_rows(path, red, t0=0, known=None):
    known = known_images() if known is None else known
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
                images = line_images(line, known)
                if isinstance(content, list) and any(isinstance(b, dict) and b.get("type") == "tool_result" for b in content):
                    for where, summary in images:
                        rows.append((t, "TRANSCRIPT %s %s" % (where, summary)))
                    continue
                origin = line.get("origin")
                fields = ["origin=%s" % json.dumps(origin, ensure_ascii=False) if origin is not None else "origin=none"]
                for key in ("isMeta", "promptSource", "turnOrigin", "permissionMode", "clientPlatform", "sentAtMs"):
                    if key in line:
                        fields.append("%s=%s" % (key, json.dumps(line[key])))
                rows.append((t, "TRANSCRIPT user %s\n      content: %s%s" % (" ".join(fields), json.dumps(short(content_text(content), 900), ensure_ascii=False),
                                                                     "".join("\n      %s %s" % (where, summary) for where, summary in images))))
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


def ax_rows(p, red):
    """RESULT, CLEANUP and WINDOW lines from the helper's kept output, timed by the file name."""
    rows = []
    for name in sorted(os.listdir(p.ax)) if os.path.isdir(p.ax) else []:
        m = re.match(r"^(\d{8}-\d{6})-(.+)\.txt$", name)
        if not m:
            continue
        t = datetime.datetime.strptime(m.group(1), "%Y%m%d-%H%M%S").timestamp()
        try:
            with open(os.path.join(p.ax, name), encoding="utf-8", errors="replace") as f:
                lines = [ln.rstrip("\n") for ln in f if ln.startswith(("RESULT", "CLEANUP", "WINDOW", "refused", "  "))]
        except OSError:
            continue
        keep = [ln for ln in lines if ln.startswith(("RESULT", "CLEANUP", "WINDOW"))]
        for ln in keep or ["(no RESULT line)"]:
            rows.append((t, red("AX %s %s" % (m.group(2), ln))))
    return rows


def cmd_report(args):
    p = Paths(default_root())
    require_setup(p)
    which = args[0] if args else "all"
    if which not in ("cli", "desktop", "all") or len(args) > 1:
        die("usage: report [cli|desktop|all]")
    red = Redactor(p)
    rows = []
    info = read_json(os.path.join(p.capture, "setup.json"), {})
    print("RPL-P7 report (%s). macOS %s, Claude Code %s, Claude Desktop %s" % (which, info.get("macos"), info.get("claude_version"), info.get("desktop_version")))
    records = load_records(p)
    targets = read_json(p.targets, {})
    wanted = set()
    os.makedirs(p.transcripts, mode=0o700, exist_ok=True)
    all_sessions = sorted(sessions(p, records), key=lambda s: s["first"])
    red.know(s["session_id"] for s in all_sessions)
    for s in all_sessions:
        kind = s.get("launcher")
        if kind not in ("cli", "desktop") or (which != "all" and which != kind):
            continue
        if transcript_problem(p, s, targets):
            continue
        path = s["transcript_path"]
        wanted.add(s["session_id"])
        if kind == "cli":
            try:
                shutil.copyfile(path, os.path.join(p.transcripts, "cli-%s.jsonl" % safe_name(s["session_id"])))
            except OSError:
                pass
        rows.append((s["first"] - 0.001, "== transcript of %s (%s%s)" % (red.session(s["session_id"]), kind, ", the probe session" if kind == "desktop" else "")))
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
    if which in ("desktop", "all"):
        rows += ax_rows(p, red)
    for path, label in ((p.pushed, "PUSH"), (p.notes, "NOTE")):
        if label == "PUSH" and which == "desktop":
            continue
        try:
            with open(path, encoding="utf-8") as f:
                for raw in f:
                    e = json.loads(raw)
                    if label == "NOTE":
                        rows.append((e["t"], red("NOTE %s: %s" % (e.get("step"), e.get("text")))))
                        continue
                    detail = ("refused: %s" % e["refused"]) if e.get("refused") else "hook=%s bytes=%s ms=%s front %s -> %s -> %s" % (
                        e.get("hook"), e.get("pushed_bytes"), e.get("push_ms"), e.get("front_before"), e.get("front_after"), e.get("front_end"))
                    for key in ("image_files_written", "image_in_transcript", "pb_check", "pb_restore"):
                        if key in e:
                            detail += " %s=%s" % (key.replace("_", "-"), json.dumps(e[key], ensure_ascii=False))
                    rows.append((e["t"], red("PUSH %s %s %s %s%s root=%s %s %s" % (
                        e.get("case"), red.session(e.get("session_id")), e.get("kind"), json.dumps(e.get("display"), ensure_ascii=False),
                        " image=%s" % e["image"] if e.get("image") else (" with-path=%s" % e["with_path"] if e.get("with_path") else ""),
                        e.get("root"), e.get("terminal", ""), detail))))
        except (OSError, ValueError):
            pass
    try:
        with open(p.log, encoding="utf-8", errors="replace") as f:
            for line in f:
                row = plan_refusal_row(line, red)
                if row and which != "desktop":
                    rows.append(row)
    except OSError:
        pass
    rows.sort(key=lambda r: r[0])
    for t, text in rows:
        print("%s  %s" % (clock(t) if t else " " * 18, text))
    print("saved state waiting: pasteboard %s, window %s" % (
        "YES (rpl7 pb-restore)" if pasteboard_waiting(p) else "no",
        "YES (rpl7 ax recover)" if os.path.exists(os.path.join(p.state, "window.json")) else "no"))


# ----------------------------------------------------------------------------------------------
# Cleanup


def cmd_cleanup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.isdir(p.records):
        die("not set up: run `rpl7 setup` first")
    if os.path.exists(p.closed):
        print("cleanup ran before: retrying what is left")
    if os.path.exists(os.path.join(p.state, "pasteboard.plist")) or os.path.exists(os.path.join(p.state, "window.json")):
        if ax_stale(p):
            print("a saved pasteboard or window is waiting, but the helper is not built: run `rpl7 setup`, then `rpl7 ax recover`")
        else:
            run_helper(p, ["recover"])
    if not ax_stale(p):
        run_helper(p, ["ax-off"])
    keys = os.path.join(p.config, "sessions")
    if os.path.isdir(keys):
        for name in os.listdir(keys):
            if name.endswith(".key"):
                os.remove(os.path.join(keys, name))
        print("deleted the session key files in %s" % keys)
    for path in (os.path.join(p.config, "settings.json"), p.desktop_settings):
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
        print("signed the isolated login out: %s" % ("yes, its item is gone" if out.returncode == 0 and gone else "check by hand (exit %d, item still there: %s); `rpl7 cleanup` can be run again" % (out.returncode, not gone)))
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


def cmd_selftest(args):
    failed = []
    swift = "--no-swift" not in args

    def check(name, got, want):
        ok = got == want
        print("%s %s%s" % ("ok  " if ok else "FAIL", name, "" if ok else ": got %r, want %r" % (got, want)))
        if not ok:
            failed.append(name)

    tmp = tempfile.mkdtemp(prefix="selftest-")
    p = Paths(os.path.join(tmp, "nakama-rpl7-probe"))
    for d in (p.root, p.bin, p.config, p.play_cli, p.play_desktop, p.images, p.capture, p.records, p.plans, p.state):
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

    def plan_of(kind, display, expect, image=None, with_path=None, template=None):
        if kind == "image":
            body, after, enter, _ = encode_image(display)
        elif kind == "path":
            body, after, enter, _ = encode_path(p.cli_image(image), display)
        else:
            body, enter, _ = {"text": encode_text, "paste": encode_paste, "keys": encode_keys}[kind](display)
            after = b""
        return {"kind": kind, "display": display, "expect": expect, "body": body.hex(), "after": after.hex(), "enter": enter.hex(),
                "image": image, "with_path": with_path, "template": template, "pb": {"count": 7, "sha": "ab" * 32} if kind == "image" else None}

    def payload_problem(plan):
        try:
            plan_payload(plan, p)
            return None
        except ValueError as err:
            return str(err)

    check("payload: a text plan holds", plan_payload(plan_of("text", "yes", "idle"), p)["expect"], "idle")
    got = plan_payload(plan_of("keys", "2", "question"), p)
    check("payload: a keys plan holds", (got["body"], got["enter"]), (b"2", b""))
    check("payload: expect busy refused", "needs expect idle" in str(payload_problem(plan_of("text", "yes", "busy"))), True)
    check("payload: keys at idle refused", "needs expect question" in str(payload_problem(plan_of("keys", "2", "idle"))), True)
    swapped = dict(plan_of("text", "yes", "idle"), body=b"rm -rf ~".hex())
    check("payload: bytes other than the text refused", payload_problem(swapped), "the plan's bytes are not its text's")
    escaped = dict(plan_of("text", "yes", "idle"), display="yes\x1b[201~")
    check("payload: an escape in the text refused", payload_problem(escaped) is not None, True)
    long_text = dict(plan_of("text", "yes", "idle"), display="x" * (MAX_TEXT + 1))
    check("payload: over the byte cap refused", payload_problem(long_text) is not None, True)
    check("payload: unknown kind refused", "unknown plan kind" in str(payload_problem(dict(plan_of("text", "yes", "idle"), kind="raw"))), True)
    got = plan_payload(plan_of("image", "What colour?", "idle", image="green"), p)
    check("payload: an image plan is Ctrl+V, then the text, then Enter", (got["body"], got["after"], got["enter"], got["wait"]),
          (b"\x16", b"What colour?", b"\r", IMAGE_WAIT))
    check("payload: an image-only plan has no text", plan_payload(plan_of("image", "", "idle", image="green"), p)["after"], b"")
    check("payload: an image plan without its pasteboard check refused", "no pasteboard check" in str(
        payload_problem(dict(plan_of("image", "x", "idle", image="green"), pb=None))), True)
    check("payload: an image name outside the colours refused", payload_problem(plan_of("image", "x", "idle", image="../etc")) is not None, True)
    check("payload: extra bytes after Ctrl+V refused", payload_problem(dict(plan_of("image", "x", "idle", image="green"), after=b"x; rm".hex())),
          "the plan's bytes are not its text's")
    got = plan_payload(plan_of("path", "What colour?", "idle", image="blue"), p)
    check("payload: a path plan pastes the probe's own copy", (got["body"], got["after"], got["path"]),
          (PASTE_START + p.cli_image("blue").encode() + PASTE_END, b" What colour?", p.cli_image("blue")))
    other_path = dict(plan_of("path", "x", "idle", image="blue"), body=(PASTE_START + b"/etc/passwd" + PASTE_END).hex())
    check("payload: a path plan with another path refused", payload_problem(other_path), "the plan's bytes are not its text's")
    tmpl = "Read {path} and name its colour."
    filled = tmpl.replace("{path}", p.cli_image("red"))
    check("payload: --with-path fills the template", plan_payload(plan_of("text", filled, "idle", with_path="red", template=tmpl), p)["path"], p.cli_image("red"))
    check("payload: --with-path with another path refused", "not its template" in str(payload_problem(
        plan_of("text", "Read /etc/passwd and name its colour.", "idle", with_path="red", template=tmpl))), True)
    check("payload: an image name on a text plan refused", payload_problem(plan_of("text", "x", "idle", image="red")) is not None, True)
    check("payload: a path plan with text holds", payload_problem(plan_of("path", "x", "idle", image="blue")), None)
    try:
        encode_path("/a\x1b[201~b", "")
        check("encode: a path holding the paste end refused", "accepted", "refused")
    except ValueError:
        check("encode: a path holding the paste end refused", "refused", "refused")

    question = rec("PermissionRequest", 4, tool_name=QUESTION_TOOL, tool_input={"questions": [{"question": "Which?", "options": [
        {"label": "Red"}, {"label": "Green"}, {"label": "Blue"}]}]})
    check("question: key 2 picks Green", question_label([start, question], sid, "2"), "Green")
    check("question: key 4 is unknowable", question_label([start, question], sid, "4"), None)
    check("question: arrows are unknowable", question_label([start, question], sid, "down,enter"), None)
    idle_plan, q_plan = {"expect": "idle"}, {"expect": "question"}
    check("verdict: prompt with outer whitespace", hook_verdict(idle_plan, "UserPromptSubmit", {"prompt": " yes\n"}, "yes", None), "prompt-exact")
    path = p.cli_image("blue")
    check("verdict: an image tag added", prompt_verdict("[Image #1] What colour?", "What colour?").split()[0], "prompt-with-image-tag")
    check("verdict: image only", prompt_verdict("[Image #1]", "").split()[0], "prompt-with-image-tag")
    check("verdict: the path left as text", prompt_verdict(path + " What colour?", "What colour?", path), "prompt-with-path")
    check("verdict: the path became an image tag", prompt_verdict("Read [Image #1] now", "Read %s now" % path, path).split()[0], "prompt-path-became-image-tag")
    check("verdict: another prompt with a tag is different", prompt_verdict("[Image #1] no", "yes").split()[0], "prompt-different")
    check("loose: tags and spaces go", loose_prompt(" [Image #2]  What  colour?\n"), "What colour?")
    ups = [rec("UserPromptSubmit", 5, prompt="[Image #1] What colour?"), rec("UserPromptSubmit", 6, prompt="other")]
    check("hook-seen: loose matches with a tag", bool(prompt_seen(ups, sid, "What colour?", 4, True)), True)
    check("hook-seen: strict does not", bool(prompt_seen(ups, sid, "What colour?", 4, False)), False)
    check("hook-seen: only after SINCE", bool(prompt_seen(ups, sid, "What colour?", 5, True)), False)
    check("hook-seen: only the session's", bool(prompt_seen(ups, "other", "What colour?", 4, True)), False)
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

    green = png_bytes(IMAGE_SIZE[0], IMAGE_SIZE[1], COLOURS["green"])
    check("png: format and size read back", image_info(green), ("png", IMAGE_SIZE[0], IMAGE_SIZE[1]))
    check("png: the same bytes every time", green == png_bytes(IMAGE_SIZE[0], IMAGE_SIZE[1], COLOURS["green"]), True)
    check("png: centre pixel", png_centre(green), COLOURS["green"])
    check("png: every colour is its own nearest", all(nearest_colour(c) == n for n, c in COLOURS.items()), True)
    check("png: far from every colour is none", nearest_colour((0, 0, 0)), None)
    check("png: known images by sha256", known_images().get(hashlib.sha256(green).hexdigest()), "green")
    w, h = 9, 5  # a re-encoded image: RGBA with Sub and Paeth filters, read through the filters
    rows_raw = b""
    for y in range(h):
        px = bytes(COLOURS["teal"]) + b"\xff"
        line = px * w
        if y % 2:
            enc = bytes([line[x] - (line[x - 4] if x >= 4 else 0) & 0xFF for x in range(len(line))])
            rows_raw += b"\x01" + enc
        else:
            rows_raw += b"\x00" + line
    head = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    reenc = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows_raw)) + chunk(b"IEND", b"")
    check("png: a re-encoded RGBA image is still named", nearest_colour(png_centre(reenc)), "teal")
    check("png: JPEG size", image_info(b"\xff\xd8\xff\xc0\x00\x11\x08\x00\x78\x00\xa0\x03" + b"\0" * 20), ("jpeg", 160, 120))
    known = known_images()
    b64 = base64.b64encode(green).decode()
    check("image: an exact test image", describe_image({"type": "base64", "media_type": "image/png", "data": b64}, known),
          "image image/png png 160x120 %d bytes test-image=exact green" % len(green))
    check("image: a re-encoded one", describe_image({"type": "base64", "media_type": "image/png", "data": base64.b64encode(reenc).decode()}, known).endswith(
        "test-image=re-encoded, looks teal"), True)
    user_line = {"type": "user", "timestamp": "2026-12-06T10:00:01.000Z", "message": {"content": [
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64}}, {"type": "text", "text": "What colour?"}]}}
    read_line = {"type": "user", "timestamp": "2026-12-06T10:00:05.000Z", "message": {"content": [{"type": "tool_result", "content": [
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64}}]}]}}
    check("transcript: a pasted image", [w for w, _ in line_images(user_line, known)], ["user"])
    check("transcript: an image a tool returned", [w for w, _ in line_images(read_line, known)], ["tool-result"])
    check("transcript: an assistant line has none", line_images({"type": "assistant", "message": {"content": []}}, known), [])
    tdir = os.path.join(p.config, "projects", path_slug(p.play_cli))
    os.makedirs(tdir)
    tpath = os.path.join(tdir, sid + ".jsonl")
    with open(tpath, "w") as f:
        f.write(json.dumps(user_line) + "\n" + json.dumps(read_line) + "\n")
    t_user = parse_time(user_line["timestamp"])
    check("transcript: images after SINCE", [w for _, w, _ in transcript_images(tpath, t_user - 1, known)], ["user", "tool-result"])
    check("transcript: SINCE leaves the earlier one out", [w for _, w, _ in transcript_images(tpath, t_user, known)], ["tool-result"])
    rows = transcript_rows(tpath, red, 0, known)
    check("report: image lines in the timeline", sum("test-image=exact green" in r[1] for r in rows), 2)
    cli_s = {"session_id": sid, "launcher": "cli", "transcript_path": tpath, "cwd": p.play_cli}
    check("transcript: a terminal session's in the probe config", transcript_problem(p, cli_s, {}), None)
    check("transcript: a terminal session's elsewhere refused", transcript_problem(p, dict(cli_s, transcript_path="/tmp/%s.jsonl" % sid), {}) is not None, True)
    check("transcript: a file not named after the session refused", transcript_problem(p, dict(cli_s, transcript_path=os.path.join(tdir, "x.jsonl")), {}) is not None, True)
    fake_claude = os.path.join(tmp, "dotclaude")
    dpath = os.path.join(fake_claude, "projects", path_slug(p.play_desktop), sid + ".jsonl")
    desk_s = {"session_id": sid, "launcher": "desktop", "transcript_path": dpath, "cwd": p.play_desktop}
    check("transcript: the probe Desktop session's own", transcript_problem(p, desk_s, {"probe_session_id": sid}, fake_claude), None)
    check("transcript: another Desktop session's refused", "only the probe Desktop session" in str(transcript_problem(p, desk_s, {"probe_session_id": "x"}, fake_claude)), True)
    check("transcript: a Desktop session outside play-desktop refused", transcript_problem(p, dict(desk_s, cwd="/tmp"), {"probe_session_id": sid}, fake_claude) is not None, True)
    check("transcript: a Desktop transcript outside projects refused", transcript_problem(
        p, dict(desk_s, transcript_path=os.path.join(tmp, sid + ".jsonl")), {"probe_session_id": sid}, fake_claude) is not None, True)
    check("transcript: no session", transcript_problem(p, None, {}), "no transcript path in the session's hooks")
    open(os.path.join(p.config, "new.png"), "wb").close()
    check("attach signal: an image file written after the push counts", new_image_files(p.config, now() - 5) >= 1, True)
    check("attach signal: none before", new_image_files(p.config, now() + 5), 0)
    make_images(p)
    check("images: every colour in images/ and play-cli", all(os.path.exists(p.image(n)) and os.path.exists(p.cli_image(n)) for n in COLOURS), True)
    check("images: names are colours only", (image_name_problem("green"), image_name_problem("../x") is not None, image_name_problem("black") is not None),
          (None, True, True))

    check("image match: the expected colour, exact", image_matches("image image/png png 160x120 9 bytes test-image=exact red", "red"), True)
    check("image match: re-encoded with the colour", image_matches("… test-image=re-encoded, looks teal", "teal"), True)
    check("image match: another test image is a mismatch", image_matches("… test-image=exact blue", "red"), False)
    check("image match: an unknown image never matches", (image_matches("… test-image=unknown", None), image_matches("… test-image=unknown", "red")), (False, False))
    d1 = {"session_id": "d1", "first": 1, "started": 1, "host_id": "local_aaaaaaaaaaaa", "claude_pid": "10"}
    d2 = {"session_id": "d2", "first": 5, "started": 5, "host_id": "local_aaaaaaaaaaaa", "claude_pid": "11"}
    d3 = {"session_id": "d3", "first": 7, "started": 7, "host_id": "local_bbbbbbbbbbbb", "claude_pid": "10"}
    check("desktop: a newer session under the same local_ id supersedes", "same Desktop session" in str(desktop_superseded(d1, [d1, d2])), True)
    check("desktop: a newer session on the same process supersedes", "same process" in str(desktop_superseded(d1, [d1, d3])), True)
    check("desktop: the newest is live", (desktop_superseded(d2, [d1, d2, d3]), desktop_superseded(d3, [d1, d2, d3])), (None, None))
    check("desktop target: a superseded probe session refused", desktop_target_problem(p, {"probe_session_id": "d1"}, [d1, d2]) is not None, True)
    check("desktop target: the live one passes", desktop_target_problem(p, {"probe_session_id": "d2"}, [d1, d2]), None)
    check("desktop target: an ended one refused", desktop_target_problem(p, {"probe_session_id": "d2"}, [d1, dict(d2, ended=True)]), "the probe session ended")
    check("desktop target: a missing one refused", desktop_target_problem(p, {"probe_session_id": "zz"}, [d1]), "the probe session is no longer in the hooks")
    # A refused push (here: no such plan) says a saved pasteboard is waiting; with no helper built
    # in this folder it only says so, and touches nothing.
    write_private(os.path.join(p.state, "pasteboard.plist"), b"x")
    env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
    env["RPL7_PROBE_ROOT"] = p.root
    out = subprocess.run([sys.executable, "-I", os.path.realpath(__file__), "tty-push", "nosuch-plan", "--unprivileged"],
                         env=env, capture_output=True, text=True, timeout=60)
    check("push refusal: a missing plan with a saved pasteboard says so", (out.returncode, "a saved pasteboard is waiting" in out.stdout,
          "refused: no such plan" in out.stderr), (1, True, True))
    os.remove(os.path.join(p.state, "pasteboard.plist"))

    here = os.path.dirname(os.path.realpath(__file__))
    try:
        core, main = helper_sources(here)
        check("helper: RPL-P5's core ends before its dispatch", (RPL5_DISPATCH in core, core.rstrip().endswith("}"), "cmdAXOff" in core), (False, True, True))
        check("helper: rpl7-ax.swift has its own dispatch", "cmdSelftest7()" in main, True)
    except ValueError as err:
        check("helper: sources", str(err), "readable")
    try:
        strip_dispatch("no marker here")
        check("helper: a core without the marker refused", "accepted", "refused")
    except ValueError:
        check("helper: a core without the marker refused", "refused", "refused")
    swift_failed = 0
    if swift:
        build = os.path.join(tmp, "build")
        os.makedirs(build)
        print("building the helper (-Onone) in a temporary folder…")
        binary, why = build_helper(here, build, optimize=False)
        check("helper: builds", why, None)
        if binary:
            for sub in ("selftest", "selftest-rpl5"):
                out = subprocess.run([binary, sub], capture_output=True, text=True, timeout=120)
                m = re.search(r"RESULT selftest failed=(\d+)", out.stdout)
                n = int(m.group(1)) if m else 1
                swift_failed += n
                print("helper %s: %s" % (sub, m.group(0) if m else "no RESULT line"))
                for ln in out.stdout.splitlines():
                    if ln.startswith("FAIL"):
                        print("  " + ln)
    else:
        print("skipped the Swift helper's build and self-tests (--no-swift)")
    shutil.rmtree(tmp)
    total = len(failed) + swift_failed
    print("RESULT selftest failed=%d" % total)
    sys.exit(1 if total else 0)


COMMANDS = {
    "setup": cmd_setup,
    "cli": cmd_cli,
    "watch": cmd_watch,
    "sessions": cmd_sessions,
    "desktop": cmd_desktop,
    "target": cmd_target,
    "images": cmd_images,
    "note": cmd_note,
    "ax": cmd_ax,
    "pb-info": cmd_pb_info,
    "pb-restore": cmd_pb_restore,
    "pb-image": cmd_pb_image,
    "idle": cmd_idle,
    "hook-seen": cmd_hook_seen,
    "image-seen": cmd_image_seen,
    "tty-plan": cmd_tty_plan,
    "tty-push": cmd_tty_push,
    "report": cmd_report,
    "cleanup": cmd_cleanup,
    "purge": cmd_purge,
    "selftest": cmd_selftest,
}
QUIET = ("idle", "hook-seen", "image-seen", "tty-push", "pb-restore", "pb-image", "cleanup", "purge", "selftest", "setup")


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
        if argv[0] not in ("selftest",):
            die("run this from a terminal app (Terminal, VS Code), not from inside a Claude session")
    if argv[0] not in QUIET:
        p = Paths(default_root())
        if os.path.isdir(p.state) and pasteboard_waiting(p):
            print("NOTE: a saved pasteboard is waiting (an image is on yours): `rpl7 pb-restore` puts yours back", file=sys.stderr)
    COMMANDS[argv[0]](argv[1:])


if __name__ == "__main__":
    main(sys.argv[1:])
