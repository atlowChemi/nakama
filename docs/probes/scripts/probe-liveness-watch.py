#!/usr/bin/env python3
"""ING-P1 (#15): watch the processes that run hooks, and log when they exit (kqueue NOTE_EXIT).

Usage: probe-liveness-watch.py CAPTURE_DIR

probe-capture.sh starts it in the background. It polls CAPTURE_DIR for new capture files written
after it started, registers an EVFILT_PROC / NOTE_EXIT filter on each new process in the file's
process chain (the helper's parent, the agent, and its ancestors, such as Desktop's `disclaimer`
wrapper), and appends one JSON line per registration and per exit to CAPTURE_DIR/liveness.jsonl
(mode 0600). It records PIDs, times, exit statuses and executable names, never payload content.
That is the signal ING-5's liveness tracking would use, so the log shows whether it fires for each
way a session ends.
"""

import json
import os
import select
import signal
import sys
import time

STARTUP_SLACK_US = 5_000_000


def now_us():
    return time.time_ns() // 1000


def main():
    if len(sys.argv) != 2:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    capture_dir = sys.argv[1]
    log_path = os.path.join(capture_dir, "liveness.jsonl")
    fd = os.open(log_path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    log = os.fdopen(fd, "a", buffering=1)

    def write(record):
        record["at_us"] = now_us()
        log.write(json.dumps(record) + "\n")

    started_us = now_us()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    write({"event": "watcher_started", "watcher_pid": os.getpid()})

    kq = select.kqueue()
    seen_files = set()
    watched = {}  # pid -> exe basename

    while True:
        try:
            names = sorted(os.listdir(capture_dir))
        except FileNotFoundError:
            write({"event": "watcher_stopped", "reason": "capture folder removed"})
            return 0
        for name in names:
            if not name.endswith(".json") or name.startswith(".") or name in seen_files:
                continue
            seen_files.add(name)
            try:
                with open(os.path.join(capture_dir, name), encoding="utf-8") as f:
                    record = json.load(f)
            except (OSError, ValueError):
                continue
            # Older captures name processes that may be gone and their PIDs reused. A few seconds
            # of slack keep a hook that ran while the watcher was starting.
            if record.get("started_at_us", 0) < started_us - STARTUP_SLACK_US:
                continue
            chain = record.get("ancestors") or [{"pid": record.get("ppid")}]
            for depth, process in enumerate(chain):
                pid = process.get("pid")
                if not isinstance(pid, int) or pid <= 1 or pid in watched:
                    continue
                exe = os.path.basename(process.get("exe") or "")
                watched[pid] = exe
                event = select.kevent(
                    pid,
                    filter=select.KQ_FILTER_PROC,
                    flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                    fflags=select.KQ_NOTE_EXIT,
                )
                entry = {"pid": pid, "depth": depth, "exe": exe, "capture": name}
                try:
                    kq.control([event], 0, 0)
                    write({"event": "watch", **entry})
                except ProcessLookupError:
                    write({"event": "already_gone", **entry})
        for event in kq.control(None, 64, 0.25):
            if event.filter == select.KQ_FILTER_PROC and event.fflags & select.KQ_NOTE_EXIT:
                status = event.data
                write(
                    {
                        "event": "exit",
                        "pid": event.ident,
                        "exe": watched.get(event.ident, ""),
                        "wait_status": status,
                        "exit_code": os.WEXITSTATUS(status) if os.WIFEXITED(status) else None,
                        "signal": os.WTERMSIG(status) if os.WIFSIGNALED(status) else None,
                    }
                )


if __name__ == "__main__":
    sys.exit(main())
