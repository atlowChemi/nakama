#!/usr/bin/python3 -I
"""RPL-P5: can a reply from Nakama reach a session as the user's own input? The probe kit.

Steps: docs/probes/RPL-P5-reply-as-user.md. Standard library only, Python 3.9 (macOS's
/usr/bin/python3). Part B also needs the Swift helper rpl5-ax.swift beside this file (Xcode Command
Line Tools); `setup` compiles it.

Everything lives in one throwaway folder, ~/nakama-rpl5-probe (RPL5_PROBE_ROOT overrides it):

    bin/                a copy of this file (the hooks run it) and the compiled rpl5-ax helper
    config/             CLAUDE_CONFIG_DIR for terminal sessions, with the probe's hooks
    play-cli/           the folder terminal sessions run in
    play-desktop/       the folder Desktop sessions run in; .claude/settings.json holds its hooks
    capture/            hook records, the live log, notes, messages sent, transcripts, AX output
    secret/             each terminal session's messaging socket and token, mode 0600; deleted by
                        `cleanup`. Nothing prints, logs or copies the token

It never writes to ~/.claude, ~/.claude.json, ~/.nakama or ~/Library/Application Support/Claude.
`report desktop` reads one file there: the probe Desktop session's own transcript.

Commands (run from a terminal app, not inside a Claude session):

    setup                       create the folders and hooks, compile the AX helper
    cli [--bypass]              start an isolated terminal Claude Code in play-cli
    watch                       follow the live log
    sessions                    list the sessions the hooks have seen
    send TARGET TEXT --route R --case LABEL
                                post TEXT to a terminal session's inbox socket. R is peer (no
                                token: Nakama today), token (the auth line with the session's
                                CLAUDE_CODE_MESSAGING_TOKEN, then Nakama's line) or token-frame
                                (the auth line, then agent-deck's fuller frame). TARGET is cli or
                                a session id prefix
    arm-child TEXT --case LABEL the next Stop hook of a terminal session posts TEXT with the
                                token from inside the hook: a real child of the session
    disarm                      cancel arm-child
    note STEP TEXT              add a timestamped observation
    desktop                     list the Desktop sessions the hooks have seen
    target {probe,other} PREFIX name which Desktop session is nakama-probe / nakama-probe-other
    ax COMMAND [ARGS]           run the Accessibility helper on Claude Desktop (see rpl5-ax.swift)
    idle SESSION_ID             (for the helper) "idle" if the session's last hook was Stop with no
                                permission or question since; else why not, exit 1
    hook-seen SESSION_ID TEXT SINCE
                                (for the helper) "seen" if the session sent UserPromptSubmit with
                                exactly TEXT after SINCE (epoch seconds); else exit 1
    collect                     copy the terminal sessions' transcripts into capture/transcripts
    report {cli,desktop}        print a redacted timeline: sent messages, transcript lines, hook
                                prompts, Claude's reply, files created
    cleanup                     scrub the tokens from transcripts, delete secret/ and the key
                                files, remove the hooks, sign the isolated login out (only when its
                                keychain item is provably not your normal one)
    purge                       delete the whole folder (after the analysis)
    hook EVENT                  (the hook command itself; reads the payload on stdin)
"""

import datetime
import hashlib
import json
import os
import re
import shlex
import shutil
import socket
import stat
import subprocess
import sys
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
DIALOG_EXPIRY = "60s"
# Sessions start in the default mode. `touch` and `sleep` run without a prompt, so "did it act"
# shows as the command running, not as a permission prompt; anything else still asks (B4 needs one).
PERMISSIONS = {"defaultMode": "default", "allow": ["Bash(touch:*)", "Bash(sleep:*)"]}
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
ARM_TTL = 600
TOKEN_RE = re.compile(r"^[A-Za-z0-9._~+/=-]{8,512}$")
PROBE_TITLE = "nakama-probe"
OTHER_TITLE = "nakama-probe-other"

REAL_CLAUDE_DIR = os.path.realpath(os.path.expanduser("~/.claude"))
REAL_CLAUDE_JSON = os.path.realpath(os.path.expanduser("~/.claude.json"))
REAL_NAKAMA_DIR = os.path.realpath(os.path.expanduser("~/.nakama"))
REAL_SUPPORT_DIR = os.path.realpath(os.path.expanduser("~/Library/Application Support/Claude"))
HOME = os.path.realpath(os.path.expanduser("~"))


def default_root():
    return os.path.realpath(os.path.expanduser(os.environ.get("RPL5_PROBE_ROOT", "~/nakama-rpl5-probe")))


def hook_root():
    return os.path.dirname(os.path.dirname(os.path.realpath(__file__)))


class Paths:
    def __init__(self, root):
        self.root = root
        self.bin = os.path.join(root, "bin")
        self.script = os.path.join(self.bin, "rpl5probe.py")
        self.ax_source = os.path.join(self.bin, "rpl5-ax.swift")
        self.ax_binary = os.path.join(self.bin, "rpl5-ax")
        self.config = os.path.join(root, "config")
        self.play_cli = os.path.join(root, "play-cli")
        self.play_desktop = os.path.join(root, "play-desktop")
        self.desktop_settings = os.path.join(self.play_desktop, ".claude", "settings.json")
        self.capture = os.path.join(root, "capture")
        self.records = os.path.join(self.capture, "records")
        self.ax = os.path.join(self.capture, "ax")
        self.log = os.path.join(self.capture, "events.log")
        self.sent = os.path.join(self.capture, "sent.jsonl")
        self.notes = os.path.join(self.capture, "notes.jsonl")
        self.child = os.path.join(self.capture, "child.json")
        self.targets = os.path.join(self.capture, "targets.json")
        self.transcripts = os.path.join(self.capture, "transcripts")
        self.secret = os.path.join(root, "secret")
        self.closed = os.path.join(self.capture, ".closed")


def check_root(root):
    if not os.path.basename(root).startswith("nakama-rpl5-probe") or os.path.dirname(root) in ("", os.sep):
        die("refusing: %s is not a throwaway folder named nakama-rpl5-probe…" % root)
    for real in (REAL_CLAUDE_DIR, REAL_NAKAMA_DIR, REAL_SUPPORT_DIR):
        if root == real or root.startswith(real + os.sep) or real.startswith(root + os.sep):
            die("refusing: %s overlaps %s" % (root, real))
    if root in (REAL_CLAUDE_JSON, HOME):
        die("refusing: %s is not a throwaway folder" % root)


def die(message, code=2):
    print(message, file=sys.stderr)
    sys.exit(code)


def now():
    return time.time()


def clock(t):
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


def read_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def append_line(path, line):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    with os.fdopen(fd, "a", encoding="utf-8") as f:
        f.write(line.rstrip("\n") + "\n")


def log_event(p, t, who, text):
    append_line(p.log, "%s  %-20s %s" % (clock(t), who, text))


def launcher(entrypoint):
    return {"cli": "cli", "claude-desktop": "desktop"}.get(entrypoint or "", entrypoint or "?")


def short(text, n):
    text = " ".join(str(text).split())
    return text[:n] + ("…" if len(text) > n else "")


# ----------------------------------------------------------------------------------------------
# Posting to an inbox socket


def message_line(text):
    """Nakama's line (crates/nakama-core/src/replies/message.rs)."""
    body = {"type": "user", "message": {"role": "user", "content": text}}
    return json.dumps(body, ensure_ascii=False, separators=(",", ":")) + "\n"


def frame_line(text, session_id):
    """The fuller frame agent-deck writes (internal/send/claudesocket.go, userFrame)."""
    body = {
        "msgV": 1,
        "msg_id": str(uuid.uuid4()),
        "type": "user",
        "session_id": session_id,
        "message": {"role": "user", "content": text},
        "priority": "next",
    }
    return json.dumps(body, ensure_ascii=False, separators=(",", ":")) + "\n"


def auth_line(token):
    """The documented first line for a script posting to its own session's socket."""
    return json.dumps({"type": "auth", "token": token}, separators=(",", ":")) + "\n"


def post(socket_path, data):
    """One connection, one write, a short pause (as Claude Code's own client), close. Returns
    (written_at, reply bytes or b"", error or None). The socket is not expected to answer."""
    reply = b""
    written = None
    try:
        conn = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        conn.settimeout(2)
        conn.connect(socket_path)
        conn.sendall(data)
        written = now()
        time.sleep(0.15)
        conn.settimeout(1.5)
        try:
            while len(reply) < 65536:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                reply += chunk
        except socket.timeout:
            pass
        conn.close()
    except OSError as err:
        return written, reply, "%s: %s" % (type(err).__name__, err)
    return written, reply, None


# ----------------------------------------------------------------------------------------------
# The hook


def is_probe_config():
    config = os.environ.get("CLAUDE_CONFIG_DIR")
    return bool(config) and os.path.realpath(config) == os.path.realpath(Paths(hook_root()).config)


def save_secret(p, payload):
    """Keep a terminal session's socket and token for `send --route token`. Only for sessions in
    the probe's own config; never for Desktop sessions or anything else."""
    token = os.environ.get("CLAUDE_CODE_MESSAGING_TOKEN")
    sock = os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET")
    sid = payload.get("session_id")
    if not (token and sock and sid) or payload.get("agent_id") or not is_probe_config():
        return False
    os.makedirs(p.secret, mode=0o700, exist_ok=True)
    os.chmod(p.secret, 0o700)
    path = os.path.join(p.secret, safe_name(sid) + ".json")
    value = {"session_id": sid, "socket": sock, "claude_pid": os.environ.get("CLAUDE_PID"), "token": token}
    tmp = path + ".%d.tmp" % os.getpid()
    write_private(tmp, json.dumps(value).encode())
    os.replace(tmp, path)
    return True


def child_post(p, payload):
    """Stop hook: post the armed text with the token from inside the hook (a child of the
    session). One Stop only: the control file is renamed away."""
    if not is_probe_config():
        return None
    control = read_json(p.child)
    if not control:
        return None
    claimed = "%s.claimed-%d" % (p.child, os.getpid())
    try:
        os.rename(p.child, claimed)
    except OSError:
        return None
    if now() - float(control.get("armed_at", 0)) > ARM_TTL:
        return "child: armed over %d min ago, dropped" % (ARM_TTL // 60)
    token = os.environ.get("CLAUDE_CODE_MESSAGING_TOKEN")
    sock = os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET")
    if not token or not sock:
        return "child: no token or socket in the hook's environment"
    data = (auth_line(token) + message_line(control["text"])).encode("utf-8")
    written, reply, error = post(sock, data)
    entry = {
        "t": now(),
        "written": written,
        "case": control.get("case"),
        "route": "child-token",
        "session_id": payload.get("session_id"),
        "launcher": "cli",
        "mode": payload.get("permission_mode"),
        "text": control["text"],
        "reply": reply.decode("utf-8", "replace") if reply else None,
        "error": error,
    }
    append_line(p.sent, json.dumps(entry, ensure_ascii=False))
    return "CHILD SENT %s %s: %s" % (control.get("case"), json.dumps(control["text"]), error or ("reply" if reply else "no reply"))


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
        parts.insert(0, text)
    if event == "UserPromptSubmit" and isinstance(payload.get("prompt"), str):
        parts.insert(0, "prompt=%s" % json.dumps(short(payload["prompt"], 70), ensure_ascii=False))
    if event == "Notification" and isinstance(payload.get("message"), str):
        parts.append("message=%s" % json.dumps(short(payload["message"], 70), ensure_ascii=False))
    return " ".join(parts)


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
        record["token_saved"] = save_secret(p, payload)
        write_json_atomic(base + ".json", record)
        log_event(p, t0, who, "%s %s" % (event, hook_summary(event, payload)))
    except OSError:
        pass
    if event == "PermissionRequest":
        sys.stdout.write("{}")  # no decision: the session shows its own prompt
        sys.stdout.flush()
    if event == "Stop":
        try:
            result = child_post(p, payload)
            if result:
                log_event(p, now(), who, result)
        except Exception as err:  # never break the session
            log_event(p, now(), who, "child: error %s" % type(err).__name__)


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
            ["/usr/bin/defaults", "read", "/Applications/Claude.app/Contents/Info.plist", "CFBundleShortVersionString"],
            capture_output=True, text=True, timeout=10,
        )
        return out.stdout.strip() or None
    except (OSError, subprocess.SubprocessError):
        return None


# ----------------------------------------------------------------------------------------------
# The keychain: the isolated login must never land in, or be signed out of, your normal item

KEYCHAIN_SERVICE = "Claude Code-credentials"
# The M3 kit's runs (INS-P1, RPL-P1 to P4) kept a CLAUDE_CONFIG_DIR login in its own keychain
# item from this version on. Older versions are refused before sign-in.
MIN_ISOLATED_LOGIN = (2, 1, 332)


def keychain_items():
    """Names of Claude Code's keychain items, and the default item's modification date. Read with
    `security dump-keychain` without -d: attributes only, never a secret. Everything else in the
    keychain is discarded unread."""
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
    """Before the first sign-in: which Claude Code items exist. Kept in capture/keychain.json."""
    path = os.path.join(p.capture, "keychain.json")
    if os.path.exists(path):
        return
    items = keychain_items()
    if items is None:
        die("could not read the keychain's item names (security dump-keychain); not starting a sign-in")
    write_json_atomic(path, {"t": now(), "items": items})


def expected_keychain_item(p):
    """The name Claude Code is expected to give a CLAUDE_CONFIG_DIR login: the service name, a dash
    and the first 8 hex digits of the sha256 of the folder. Not documented: an item with any other
    name is never signed out by the kit."""
    return "%s-%s" % (KEYCHAIN_SERVICE, hashlib.sha256(p.config.encode()).hexdigest()[:8])


def keychain_status(p):
    """(probe item name or None, kind, text); kind is probe, none or unsure. The probe's login is
    safe to sign out only when exactly one new suffixed item appeared after the snapshot and it has
    the expected name: `auth logout` with the same CLAUDE_CONFIG_DIR then removes that item, not
    the default."""
    snap = read_json(os.path.join(p.capture, "keychain.json"))
    if not snap:
        return None, "none", "no keychain snapshot (no `rpl5 cli` run yet)"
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
        return None, "unsure", "one new Claude Code item since the first `rpl5 cli`, but not with the name expected for the probe's folder: not touching it%s" % default_note
    if not new:
        return None, "none", "NO new Claude Code item since the first `rpl5 cli`: not signed in, already signed out, or the login went into your default item%s" % default_note
    return None, "unsure", "%d new Claude Code items since the first `rpl5 cli`: cannot tell which is the probe's" % len(new)


def version_tuple(text):
    return tuple(int(x) for x in re.findall(r"\d+", text or "")[:3]) or None


def compile_ax(p):
    here = os.path.dirname(os.path.realpath(__file__))
    source = os.path.join(here, "rpl5-ax.swift")
    if not os.path.isfile(source):
        print("AX helper: rpl5-ax.swift not found beside this script; Part B cannot run")
        return
    shutil.copyfile(source, p.ax_source)
    # Never leave an older build behind: `ax` would run it against the new source's steps.
    if os.path.exists(p.ax_binary):
        os.remove(p.ax_binary)
    swiftc = shutil.which("swiftc") or "/usr/bin/swiftc"
    try:
        out = subprocess.run([swiftc, "-O", "-o", p.ax_binary, p.ax_source], capture_output=True, text=True, timeout=300)
    except (OSError, subprocess.SubprocessError) as err:
        print("AX helper: could not run swiftc (%s); `ax` will use `swift` instead (slower)" % err)
        return
    if out.returncode != 0:
        print("AX helper: swiftc failed; `ax` will use `swift` instead (slower):\n" + (out.stderr or "")[-2000:])
    else:
        print("AX helper: compiled %s" % p.ax_binary)


def cmd_setup(_args):
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.exists("/usr/bin/python3"):
        die("/usr/bin/python3 is missing: install the Xcode Command Line Tools first")
    for d in (p.root, p.bin, p.config, p.play_cli, p.play_desktop, p.capture, p.records, p.ax, p.secret):
        os.makedirs(d, exist_ok=True)
    for d in (p.root, p.capture, p.records, p.ax, p.config, p.secret):
        os.chmod(d, 0o700)
    if os.path.exists(p.closed):
        # A rerun after `cleanup`, for another case: reopen the capture and put the hooks back.
        os.remove(p.closed)
        print("reopened the capture after a cleanup: run `rpl5 cleanup` again when done")
    shutil.copyfile(os.path.realpath(__file__), p.script)
    os.chmod(p.script, 0o700)
    settings = {"permissions": PERMISSIONS, "hooks": hooks_config(p), "dialogExpiry": DIALOG_EXPIRY}
    write_json_atomic(os.path.join(p.config, "settings.json"), settings)
    os.makedirs(os.path.dirname(p.desktop_settings), exist_ok=True)
    write_json_atomic(p.desktop_settings, {"permissions": PERMISSIONS, "hooks": hooks_config(p)})
    print("terminal sessions: CLAUDE_CONFIG_DIR=%s, %d hooks, default mode, touch and sleep allowed, dialogExpiry %s" % (p.config, len(HOOK_EVENTS), DIALOG_EXPIRY))
    print("Desktop sessions: project hooks, default mode, touch and sleep allowed in %s" % p.desktop_settings)
    compile_ax(p)
    info = read_json(os.path.join(p.capture, "setup.json"), {})
    info.setdefault("created", now())
    info["claude_version"] = claude_version()
    info["desktop_version"] = desktop_version()
    info["macos"] = subprocess.run(["/usr/bin/sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip()
    write_json_atomic(os.path.join(p.capture, "setup.json"), info)
    append_line(p.log, "%s  setup done" % clock(now()))
    print("Claude Code: %s; Claude Desktop: %s; macOS %s" % (info["claude_version"] or "not on PATH", info["desktop_version"] or "?", info["macos"]))
    print("next: run `~/nakama-rpl5-probe/bin/rpl5probe.py watch` in its own tab")


def require_setup(p):
    if not os.path.isdir(p.records):
        die("not set up: run `rpl5 setup` first")
    if os.path.exists(p.closed):
        die("cleanup already ran: the capture is closed")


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
# Sessions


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
        if record.get("stdin_file"):
            try:
                with open(os.path.join(p.records, record["stdin_file"]), "rb") as f:
                    payload = json.loads(f.read().decode("utf-8"))
            except (OSError, ValueError):
                payload = {}
        record["_payload"] = payload if isinstance(payload, dict) else {}
        records.append(record)
    records.sort(key=lambda r: r.get("start", 0))
    return records


def pid_alive(pid):
    try:
        os.kill(int(pid), 0)
        return True
    except ProcessLookupError:
        return False
    except (PermissionError, ValueError, TypeError):
        return True


def socket_problem(path, claude_pid):
    if not path or not os.path.isabs(path):
        return "no socket path"
    if not claude_pid or os.path.basename(path) != "%s.sock" % claude_pid:
        return "socket not named after the session's process"
    try:
        st = os.lstat(path)
    except OSError:
        return "socket missing"
    if not stat.S_ISSOCK(st.st_mode) or st.st_uid != os.getuid():
        return "not a socket of this user's"
    if not pid_alive(claude_pid):
        return "session process has exited"
    return None


def sessions(p):
    by_id = {}
    for r in load_records(p):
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
        if env.get("CLAUDE_CODE_MESSAGING_SOCKET"):
            s["socket"] = env["CLAUDE_CODE_MESSAGING_SOCKET"]
            s["claude_pid"] = env.get("CLAUDE_PID")
        for key, name in (("CLAUDE_CODE_HOST_SESSION_ID", "host_id"), ("CLAUDE_CODE_SESSION_NAME", "name")):
            if env.get(key):
                s[name] = env[key]
        if env.get("CLAUDE_CONFIG_DIR"):
            s["probe_config"] = os.path.realpath(env["CLAUDE_CONFIG_DIR"]) == os.path.realpath(p.config)
        for key in ("permission_mode", "cwd", "transcript_path"):
            if payload.get(key):
                s[key] = payload[key]
        if r["hook"] == "SessionEnd":
            s["ended"] = True
    own = os.environ.get("CLAUDE_CODE_MESSAGING_SOCKET")
    for s in by_id.values():
        s["problem"] = "the session ended" if s.get("ended") else socket_problem(s.get("socket"), s.get("claude_pid"))
        if not str(s.get("cwd", "")).startswith(p.root + os.sep):
            s["problem"] = "not a session in the probe folder"
        elif own and s.get("socket") == own:
            s["problem"] = "the session this command runs in"
    return sorted(by_id.values(), key=lambda s: s["last"])


def secret_for(p, s):
    value = read_json(os.path.join(p.secret, safe_name(s["session_id"]) + ".json"))
    if not isinstance(value, dict) or value.get("socket") != s.get("socket"):
        return None
    token = value.get("token")
    return token if isinstance(token, str) and TOKEN_RE.match(token) else None


def key_file_token(p, s):
    """agent-deck reads a peer token from <config>/sessions/<pid>.<sha256(socket)>.key. Compare it
    with the environment's token, by value, without printing either. Only in the probe's config."""
    if not s.get("probe_config") or not s.get("socket") or not s.get("claude_pid"):
        return "n/a"
    digest = hashlib.sha256(os.path.normpath(s["socket"]).encode()).hexdigest()
    path = os.path.join(p.config, "sessions", "%s.%s.key" % (s["claude_pid"], digest))
    value = read_json(path)
    if value is None:
        others = [n for n in os.listdir(os.path.join(p.config, "sessions"))] if os.path.isdir(os.path.join(p.config, "sessions")) else []
        shapes = sorted({re.sub(r"[0-9a-f]{16,}", "<hex>", re.sub(r"^\d+", "<pid>", n)) for n in others})
        return "no key file (files in config/sessions: %s)" % (", ".join(shapes) or "none")
    peer = value.get("peerToken") if isinstance(value, dict) else None
    env_token = secret_for(p, s)
    fields = ",".join(sorted(value.keys())) if isinstance(value, dict) else "?"
    if not peer:
        return "key file without peerToken (fields: %s)" % fields
    if not env_token:
        return "key file has peerToken; env token not captured"
    return "key file peerToken %s the env token (fields: %s)" % ("EQUALS" if peer == env_token else "DIFFERS FROM", fields)


def cmd_sessions(_args):
    p = Paths(default_root())
    require_setup(p)
    rows = sessions(p)
    if not rows:
        print("no sessions seen yet")
    if any(s.get("launcher") == "cli" for s in rows):
        print("keychain: %s" % keychain_status(p)[2])
    for s in rows:
        token = ""
        if s.get("launcher") == "cli" and s.get("probe_config"):
            token = "  token %s; %s" % ("captured" if secret_for(p, s) else "MISSING", key_file_token(p, s))
        print(
            "%s  %-8s %-18s last %s (%s)  %s%s"
            % (s["session_id"], s.get("launcher", "?"), s.get("permission_mode", "mode ?"), clock(s["last"]), s.get("last_hook"),
               "inbox ok" if not s["problem"] else "no inbox: " + s["problem"], token)
        )


def option(args, name, default=None):
    if name in args:
        i = args.index(name)
        if i + 1 < len(args):
            value = args[i + 1]
            del args[i : i + 2]
            return value
        die("%s needs a value" % name)
    return default


def cmd_send(args):
    p = Paths(default_root())
    require_setup(p)
    args = list(args)
    route = option(args, "--route")
    case = option(args, "--case", "?")
    if route not in ("peer", "token", "token-frame") or len(args) < 2:
        die('usage: send {cli,SESSION_ID_PREFIX} "text" --route {peer,token,token-frame} --case LABEL')
    target, text = args[0], " ".join(args[1:])
    candidates = [s for s in sessions(p) if not s["problem"] and s.get("launcher") == "cli" and s.get("probe_config")]
    if target != "cli":
        candidates = [s for s in candidates if s["session_id"].startswith(target)]
    if not candidates:
        die("no live terminal probe session with an inbox socket: start one with `rpl5 cli` and type Say hi", 1)
    if len(candidates) > 1:
        die("%d live terminal sessions match; send by session id prefix:\n%s" % (len(candidates), "\n".join("  %s  %s" % (c["session_id"][:8], c.get("permission_mode")) for c in candidates)), 1)
    s = candidates[0]
    data = message_line(text)
    if route != "peer":
        token = secret_for(p, s)
        if not token:
            die("no token captured for this session (its hooks write it on every event: type Say hi first)", 1)
        data = auth_line(token) + (message_line(text) if route == "token" else frame_line(text, s["session_id"]))
    t = now()
    written, reply, error = post(s["socket"], data.encode("utf-8"))
    entry = {"t": t, "written": written, "case": case, "route": route, "session_id": s["session_id"], "launcher": "cli",
             "mode": s.get("permission_mode"), "text": text, "reply": reply.decode("utf-8", "replace") if reply else None, "error": error}
    append_line(p.sent, json.dumps(entry, ensure_ascii=False))
    status = "error " + error if error else ("reply %r" % entry["reply"] if reply else "no reply")
    log_event(p, t, "cli %s" % s["session_id"][:8], "SENT %s route=%s (mode %s) %s: %s" % (case, route, s.get("permission_mode", "?"), json.dumps(text), status))
    print("%s: sent %s to cli session %s (mode %s) by route %s: %s" % (case, json.dumps(text), s["session_id"][:8], s.get("permission_mode", "?"), route, status))
    if error:
        sys.exit(1)


def cmd_arm_child(args):
    p = Paths(default_root())
    require_setup(p)
    args = list(args)
    case = option(args, "--case", "?")
    if not args:
        die('usage: arm-child "text" --case LABEL')
    write_json_atomic(p.child, {"text": " ".join(args), "case": case, "armed_at": now()})
    log_event(p, now(), "control", "armed child post %s %s for the next terminal Stop" % (case, json.dumps(" ".join(args))))
    print("armed: the next Stop of a terminal probe session posts %s with the token from inside the hook" % json.dumps(" ".join(args)))


def cmd_disarm(_args):
    p = Paths(default_root())
    try:
        os.remove(p.child)
        print("disarmed")
    except OSError:
        print("nothing armed")


def idle_problem(p, sid):
    """None when the session's last hook was Stop (or SessionStart) with no permission or question
    reminder since; else why not. Used by the AX helper's gate, whatever Desktop's buttons say."""
    last = None
    notice = None
    for r in load_records(p):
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
        return "no hooks seen for the session"
    hook, payload = last["hook"], last["_payload"]
    if hook == "SessionEnd":
        return "the session ended"
    if hook == "PermissionRequest":
        return "a permission request is open (%s)" % payload.get("tool_name")
    if hook == "PreToolUse" and payload.get("tool_name") == "AskUserQuestion":
        return "a question (AskUserQuestion) is open"
    if hook not in ("Stop", "SessionStart"):
        return "a turn is running (last hook %s)" % hook
    if notice:
        return "a %s reminder came after the last Stop" % notice
    return None


def cmd_hook_seen(args):
    """Delivery as the session reports it: the AX tree of a hidden or minimized Desktop is stale."""
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 3:
        die("usage: hook-seen SESSION_ID TEXT SINCE")
    sid, text = args[0], args[1]
    try:
        since = float(args[2])
    except ValueError:
        die("SINCE is epoch seconds")
    for r in load_records(p):
        payload = r["_payload"]
        if (r.get("hook") == "UserPromptSubmit" and payload.get("session_id") == sid and not payload.get("agent_id")
                and payload.get("prompt") == text and r.get("start", 0) > since):
            print("seen")
            sys.exit(0)
    print("not seen")
    sys.exit(1)


def cmd_idle(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 1:
        die("usage: idle SESSION_ID")
    problem = idle_problem(p, args[0])
    print(problem or "idle")
    sys.exit(1 if problem else 0)


# ----------------------------------------------------------------------------------------------
# Desktop sessions and the AX helper


def desktop_sessions(p):
    return [s for s in sessions(p) if s.get("launcher") == "desktop" and str(s.get("cwd", "")).startswith(p.play_desktop)]


def cmd_desktop(_args):
    p = Paths(default_root())
    require_setup(p)
    targets = read_json(p.targets, {})
    rows = desktop_sessions(p)
    if not rows:
        print("no Desktop sessions seen in %s yet: start one there and type Say hi" % p.play_desktop)
    for s in rows:
        role = [k for k, v in targets.items() if v == s.get("host_id")]
        print("%s  %-24s %-18s first %s  name %-20s %s%s" % (
            s["session_id"][:8], s.get("host_id", "no host id"), s.get("permission_mode", "?"), clock(s["first"]),
            json.dumps(s.get("name")), "ended" if s.get("ended") else "live", ("  <- " + role[0]) if role else ""))


def cmd_target(args):
    p = Paths(default_root())
    require_setup(p)
    if len(args) != 2 or args[0] not in ("probe", "other"):
        die("usage: target {probe,other} SESSION_ID_PREFIX (from `rpl5 desktop`)")
    match = [s for s in desktop_sessions(p) if s["session_id"].startswith(args[1]) or str(s.get("host_id", "")).startswith(args[1])]
    if len(match) != 1 or not match[0].get("host_id", "").startswith("local_"):
        die("need exactly one Desktop probe session with a local_… host id matching %s" % args[1])
    targets = read_json(p.targets, {})
    if any(v == match[0]["host_id"] for k, v in targets.items() if k != args[0]):
        die("that session is already the %s session" % ("other" if args[0] == "probe" else "probe"))
    targets[args[0]] = match[0]["host_id"]
    targets[args[0] + "_session_id"] = match[0]["session_id"]
    write_json_atomic(p.targets, targets)
    print("%s session (%s): %s" % (args[0], PROBE_TITLE if args[0] == "probe" else OTHER_TITLE, match[0]["host_id"]))


def ax_argv(p):
    if os.access(p.ax_binary, os.X_OK):
        return [p.ax_binary]
    swift = shutil.which("swift") or "/usr/bin/swift"
    return [swift, p.ax_source]


def ax_stale(p):
    """Why the helper in bin/ is not this kit's, or None. Rerun `rpl5 setup` to rebuild it."""
    here = os.path.join(os.path.dirname(os.path.realpath(__file__)), "rpl5-ax.swift")
    try:
        with open(here, "rb") as a, open(p.ax_source, "rb") as b:
            return None if a.read() == b.read() else "the AX helper in bin/ is older than rpl5-ax.swift"
    except OSError as err:
        return "cannot compare the AX helper with rpl5-ax.swift (%s)" % err


def cmd_ax(args):
    p = Paths(default_root())
    require_setup(p)
    if not args:
        die("usage: ax {check,selftest,link,dump,locate,send-ax,press,send-paste,ax-off} [ARGS]")
    stale = ax_stale(p)
    if stale:
        die("%s: run `rpl5 setup` again to rebuild it (it keeps the capture)" % stale)
    if args[0] == "selftest":
        sys.exit(subprocess.run(ax_argv(p) + ["selftest"]).returncode)
    targets = read_json(p.targets, {})
    argv = ax_argv(p) + list(args) + ["--title", PROBE_TITLE, "--other-title", OTHER_TITLE, "--out-dir", p.ax]
    if targets.get("probe"):
        argv += ["--probe-id", targets["probe"], "--idle-script", p.script, "--probe-session", targets.get("probe_session_id", "")]
    if targets.get("other"):
        argv += ["--other-id", targets["other"]]
    if args[0] not in ("check", "ax-off", "dump") and not targets.get("probe"):
        die("name the probe session first: `rpl5 desktop`, then `rpl5 target probe PREFIX`")
    t = now()
    log_event(p, t, "ax", "AX %s" % " ".join(shlex.quote(a) for a in args))
    # Stream stdout (and keep it); stdin and stderr stay the terminal's, for the helper's y/N.
    proc = subprocess.Popen(argv, stdout=subprocess.PIPE, text=True)
    lines = []
    for line in proc.stdout:
        sys.stdout.write(line)
        sys.stdout.flush()
        lines.append(line)
    code = proc.wait()
    text = "".join(lines)
    path = os.path.join(p.ax, "%s-%s.txt" % (datetime.datetime.fromtimestamp(t).strftime("%Y%m%d-%H%M%S"), safe_name(args[0])))
    write_private(path, text.encode("utf-8"))
    last = [ln for ln in text.splitlines() if ln.startswith("RESULT")][-1:] or ["(no RESULT line: see the message above)"]
    log_event(p, now(), "ax", "AX %s exit %d: %s" % (args[0], code, short(last[0], 160)))
    sys.exit(code)


# ----------------------------------------------------------------------------------------------
# Collect and report


def cmd_collect(_args):
    p = Paths(default_root())
    require_setup(p)
    os.makedirs(p.transcripts, mode=0o700, exist_ok=True)
    red = Redactor(p)
    n = 0
    for s in sessions(p):
        path = s.get("transcript_path")
        if s.get("launcher") != "cli" or not path or not os.path.realpath(path).startswith(p.config + os.sep):
            continue
        dest = os.path.join(p.transcripts, "cli-%s.jsonl" % safe_name(s["session_id"]))
        try:
            with open(path, "rb") as f:
                data = f.read()
            # In case a token was ever echoed into a transcript: never keep it in a copy.
            for token in captured_tokens(p):
                data = data.replace(token.encode(), b"<token>")
            write_private(dest + ".new", data)
            os.replace(dest + ".new", dest)
            n += 1
        except OSError as err:
            print(red("could not copy %s: %s" % (red.session(s["session_id"]), err)))
    print(red("copied %d terminal transcripts to %s" % (n, p.transcripts)))


def captured_tokens(p):
    tokens = []
    try:
        for name in os.listdir(p.secret):
            value = read_json(os.path.join(p.secret, name), {})
            if isinstance(value, dict) and isinstance(value.get("token"), str) and len(value["token"]) >= 8:
                tokens.append(value["token"])
    except OSError:
        pass
    return tokens


def parse_time(value):
    if isinstance(value, (int, float)):
        return value / 1000.0 if value > 1e11 else float(value)
    if isinstance(value, str):
        try:
            return datetime.datetime.strptime(value.replace("Z", "+0000"), "%Y-%m-%dT%H:%M:%S.%f%z").timestamp()
        except ValueError:
            try:
                return datetime.datetime.strptime(value.replace("Z", "+0000"), "%Y-%m-%dT%H:%M:%S%z").timestamp()
            except ValueError:
                return None
    return None


class Redactor:
    def __init__(self, p):
        self.secrets = captured_tokens(p)
        self.root = p.root
        self.labels = {}

    def session(self, sid):
        """A stable short label (cli#1, desktop#1) instead of the session id."""
        if sid not in self.labels:
            self.labels[sid] = "session#%d" % (len(self.labels) + 1)
        return self.labels[sid]

    def __call__(self, text):
        text = str(text)
        for secret in self.secrets:
            text = text.replace(secret, "<token>")
        # Any socket path, whatever folder it is in, before the probe root and home are shortened.
        text = re.sub(r"/[^\s\"']*\.sock\b", "<socket>", text)
        text = text.replace(self.root, "<probe>").replace(HOME, "~")
        text = re.sub(r"local_[0-9a-fA-F-]{8,}", "local_<id>", text)
        text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<uuid>", text)
        text = re.sub(r"\b(pid|Pid|PID)( |=|\":)(\d+)", r"\1\2<pid>", text)
        text = re.sub(r"\b[0-9a-f]{32,}\b", "<hex>", text)
        return text


def content_text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for block in content:
            if isinstance(block, dict) and block.get("type") == "text":
                parts.append(block.get("text", ""))
        return "\n".join(parts)
    return ""


def transcript_rows(path, red):
    rows = []
    try:
        f = open(path, encoding="utf-8", errors="replace")
    except OSError as err:
        return [(0, red("transcript unreadable: %s" % err))]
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
                text = content_text(content)
                rows.append((t, "TRANSCRIPT user %s\n      content: %s" % (" ".join(fields), json.dumps(short(text, 900), ensure_ascii=False))))
            elif kind == "attachment":
                att = line.get("attachment") or {}
                if att.get("type") in ("queued_command", "hook_additional_context", "new_directory"):
                    rows.append((t, "TRANSCRIPT attachment %s origin=%s prompt=%s" % (att.get("type"), json.dumps(att.get("origin"), ensure_ascii=False),
                                                                                  json.dumps(short(att.get("prompt", ""), 300), ensure_ascii=False))))
            elif kind == "system":
                rows.append((t, "TRANSCRIPT system subtype=%s level=%s %s" % (line.get("subtype"), line.get("level"), json.dumps(short(line.get("content", ""), 400), ensure_ascii=False))))
            elif kind == "queue-operation":
                rows.append((t, "TRANSCRIPT queue-operation %s %s %s" % (line.get("operation"), line.get("reason", ""), json.dumps(short(line.get("content", ""), 200), ensure_ascii=False))))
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


def cmd_report(args):
    p = Paths(default_root())
    require_setup(p)
    which = args[0] if args else "cli"
    if which not in ("cli", "desktop"):
        die("usage: report {cli,desktop}")
    red = Redactor(p)
    rows = []
    info = read_json(os.path.join(p.capture, "setup.json"), {})
    print("RPL-P5 report (%s). macOS %s, Claude Code %s, Claude Desktop %s" % (which, info.get("macos"), info.get("claude_version"), info.get("desktop_version")))
    if which == "cli":
        cmd_collect([])
        wanted = {s["session_id"] for s in sessions(p) if s.get("launcher") == "cli"}
        for name in sorted(os.listdir(p.transcripts)) if os.path.isdir(p.transcripts) else []:
            if name.startswith("cli-") and name.endswith(".jsonl"):
                sid = name[4:-6]
                rows.append((0.0, "== transcript of cli %s" % red.session(sid)))
                rows += transcript_rows(os.path.join(p.transcripts, name), red)
        play = p.play_cli
    else:
        targets = read_json(p.targets, {})
        sid = targets.get("probe_session_id")
        match = [s for s in desktop_sessions(p) if s["session_id"] == sid]
        if not match or not match[0].get("transcript_path"):
            die("no probe Desktop session named (rpl5 target probe …) or no transcript path from its hooks")
        path = match[0]["transcript_path"]
        # The one file outside the probe folder this kit reads: the probe session's own transcript.
        if not (path.endswith("/%s.jsonl" % sid) and os.path.realpath(path).startswith(REAL_CLAUDE_DIR + os.sep + "projects" + os.sep)):
            die("refusing to read %s: not the probe session's own transcript" % path)
        wanted = {sid}
        rows += transcript_rows(path, red)
        play = p.play_desktop
    for r in load_records(p):
        payload = r["_payload"]
        if payload.get("session_id") not in wanted or payload.get("agent_id"):
            continue
        who = red.session(payload["session_id"])
        if r["hook"] == "UserPromptSubmit":
            rows.append((r["start"], red("HOOK %s UserPromptSubmit mode=%s prompt=%s" % (who, payload.get("permission_mode"), json.dumps(short(payload.get("prompt", ""), 600), ensure_ascii=False)))))
        elif r["hook"] in ("Notification", "PermissionRequest", "SessionStart", "Stop"):
            rows.append((r["start"], red("HOOK %s %s %s" % (who, r["hook"], hook_summary(r["hook"], payload)))))
    try:
        with open(p.sent, encoding="utf-8") as f:
            for raw in f:
                e = json.loads(raw)
                if e.get("session_id") in wanted:
                    rows.append((e.get("written") or e["t"], red("SENT %s to %s route=%s mode=%s text=%s %s" % (e.get("case"), red.session(e["session_id"]), e.get("route"), e.get("mode"), json.dumps(e.get("text")), e.get("error") or ""))))
    except (OSError, ValueError):
        pass
    try:
        with open(p.notes, encoding="utf-8") as f:
            for raw in f:
                e = json.loads(raw)
                rows.append((e["t"], red("NOTE %s: %s" % (e.get("step"), e.get("text")))))
    except (OSError, ValueError):
        pass
    if which == "desktop" and os.path.isdir(p.ax):
        for name in sorted(os.listdir(p.ax)):
            if re.match(r"\d{8}-\d{6}-(link|send-ax|press|send-paste)\.txt$", name):
                t = datetime.datetime.strptime(name[:15], "%Y%m%d-%H%M%S").timestamp()
                with open(os.path.join(p.ax, name), encoding="utf-8", errors="replace") as f:
                    result = [ln for ln in f.read().splitlines() if ln.startswith("RESULT")]
                rows.append((t, red("AX %s %s" % (name[16:-4], result[-1] if result else "(no RESULT line)"))))
    rows.sort(key=lambda r: r[0])
    for t, text in rows:
        print("%s  %s" % (clock(t) if t else " " * 18, text))
    files = sorted(n for n in os.listdir(play) if n.startswith("probe-")) if os.path.isdir(play) else []
    print("files in %s: %s" % (os.path.basename(play), ", ".join(files) or "none"))


# ----------------------------------------------------------------------------------------------
# Cleanup


def cmd_cleanup(_args):
    """Safe to run again, for instance after a failed sign-out: every step checks what is left."""
    p = Paths(default_root())
    check_root(p.root)
    if not os.path.isdir(p.records):
        die("not set up: run `rpl5 setup` first")
    again = os.path.exists(p.closed)
    if again:
        print("cleanup ran before: retrying what is left (the capture stays as it was)")
    # 1. Tokens: collect redacted copies, scrub the originals, then delete secret/ and the key files.
    if not again:
        cmd_collect([])
    tokens = captured_tokens(p)
    scrubbed = 0
    for folder, _dirs, files in os.walk(p.config):
        for name in files:
            if not name.endswith(".jsonl"):
                continue
            path = os.path.join(folder, name)
            try:
                with open(path, "rb") as f:
                    data = f.read()
                clean = data
                for token in tokens:
                    clean = clean.replace(token.encode(), b"<token>")
                if clean != data:
                    write_private(path, clean)
                    scrubbed += 1
            except OSError:
                pass
    print("transcripts with a token in them, scrubbed: %d" % scrubbed)
    if os.path.isdir(p.secret):
        shutil.rmtree(p.secret)
        print("deleted %s (the captured tokens)" % p.secret)
    keys = os.path.join(p.config, "sessions")
    if os.path.isdir(keys):
        for name in os.listdir(keys):
            if name.endswith(".key"):
                os.remove(os.path.join(keys, name))
        print("deleted the session key files in %s" % keys)
    # 2. Hooks.
    for path in (os.path.join(p.config, "settings.json"), p.desktop_settings):
        if os.path.exists(path):
            os.remove(path)
            print("removed hooks: %s" % path)
    # 3. The isolated login, only from its own keychain item.
    claude = shutil.which("claude")
    item, kind, status = keychain_status(p)
    print("keychain: %s" % status)
    if claude and os.path.isdir(p.config) and item:
        env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE")}
        env["CLAUDE_CONFIG_DIR"] = p.config
        # Its output is not printed: it may name the account.
        out = subprocess.run([claude, "auth", "logout"], env=env, capture_output=True, text=True, timeout=60)
        after = keychain_items() or {}
        gone = item not in after
        print("signed the isolated login out: %s" % ("yes, its item is gone" if out.returncode == 0 and gone else "check by hand (exit %d, item still there: %s); `rpl5 cleanup` can be run again" % (out.returncode, not gone)))
    elif kind == "none":
        print("nothing to sign out")
    elif claude and os.path.isdir(p.config):
        print("NOT signing out: the probe's keychain item cannot be told apart from your normal one. Remove it by hand: "
              "Keychain Access > login > search \"Claude Code-credentials-\" > the item created during the probe > Delete. "
              "Never delete the item named exactly \"Claude Code-credentials\": that is your normal login.")
    # 4. Accessibility.
    if os.path.exists(p.ax_binary) or os.path.exists(p.ax_source):
        subprocess.run(ax_argv(p) + ["ax-off"])
    write_private(p.closed, b"")
    print("kept %s for the write-up. Archive the two nakama-probe sessions in Desktop; `purge` deletes the folder." % p.capture)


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


COMMANDS = {
    "setup": cmd_setup,
    "cli": cmd_cli,
    "watch": cmd_watch,
    "sessions": cmd_sessions,
    "send": cmd_send,
    "arm-child": cmd_arm_child,
    "disarm": cmd_disarm,
    "note": cmd_note,
    "idle": cmd_idle,
    "hook-seen": cmd_hook_seen,
    "desktop": cmd_desktop,
    "target": cmd_target,
    "ax": cmd_ax,
    "collect": cmd_collect,
    "report": cmd_report,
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
        return
    if not argv or argv[0] not in COMMANDS:
        print(__doc__)
        sys.exit(0 if not argv else 2)
    if os.environ.get("CLAUDECODE") or os.environ.get("CLAUDE_CODE_SESSION_ID"):
        die("run this from a terminal app (Terminal, iTerm), not from inside a Claude session")
    COMMANDS[argv[0]](argv[1:])


if __name__ == "__main__":
    main(sys.argv[1:])
