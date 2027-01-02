"""Count Cargo build activity without keeping command arguments, paths or test output."""
import json
import os
import selectors
import signal
import subprocess
import sys
import time
from pathlib import Path

def output(cargo):
    # A long-lived test child may inherit stdout. Only the direct process
    # controls completion. Drain the remaining pipe once, within a fixed bound.
    with selectors.DefaultSelector() as selector:
        os.set_blocking(cargo.stdout.fileno(), False)
        selector.register(cargo.stdout, selectors.EVENT_READ)
        tail = b""
        limit = 1024 * 1024
        while limit:
            done = cargo.poll() is not None
            if not done and not selector.select(0.1):
                continue
            chunk = cargo.stdout.read(65536)
            if not chunk:
                break
            if done:
                limit -= min(len(chunk), limit)
            rows = (tail + chunk).split(b'\n')
            tail = rows.pop()
            for row in rows:
                yield row + b'\n'
            if len(tail) > 4 * 1024 * 1024 or not tail.startswith(b'{'):
                yield tail
                tail = b""
        if tail:
            yield tail

def run(args):
    state = Path(subprocess.check_output(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], text=True
    ).strip()) / "devbox-verification"
    state.mkdir(exist_ok=True)
    started = time.time_ns() // 1_000_000
    # The supervisor signals the entire child group, including Cargo.
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: None)
    cmd = ["cargo", args[0], "--message-format=json-render-diagnostics", *args[1:]]
    compiled = fresh = 0
    finished = False
    with subprocess.Popen(cmd, stdout=subprocess.PIPE) as cargo:
        for line in output(cargo):
            if not finished and line.startswith(b'{'):
                try:
                    item = json.loads(line)
                except (ValueError, UnicodeError):
                    item = None
                reason = item.get('reason') if isinstance(item, dict) else None
                if reason == 'compiler-artifact':
                    fresh += item.get('fresh') is True
                    compiled += item.get('fresh') is False
                    continue
                if reason == 'build-finished':
                    finished = item.get('success') is True
                    continue
                if reason in ('build-script-executed', 'compiler-message'):
                    continue
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
    status = 'compiled' if compiled else 'fresh' if fresh and finished else 'unknown'
    code = cargo.returncode if cargo.returncode >= 0 else 128 - cargo.returncode
    record = dict(started_ms=started, status=status, compiled=compiled, fresh=fresh, exit_code=code)
    with (state / 'cargo.jsonl').open('a') as stream:
        stream.write(json.dumps(record) + '\n')
    print(f'Cargo ({status}) compiled={compiled}, fresh={fresh}', file=sys.stderr)
    return code

if __name__ == '__main__':
    sys.exit(run(sys.argv[1:]))
