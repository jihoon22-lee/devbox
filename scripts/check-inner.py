"""Run the full local check inside verify-resources.py, without taking another lock."""
import fcntl
import os
import selectors
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from collections import deque
from contextlib import ExitStack

THREADS = '--test-threads=' + (os.environ.get('RUST_TEST_THREADS') or '2')
BEFORE = [
    ['python3', '-B', '-m', 'unittest', 'discover', '-s', suite]
    for suite in ('scripts/tests', 'xtask/tests', 'acceptance/harness')
] + [
    ['bash', 'scripts/banned-words.sh'],
    ['pnpm', 'exec', 'biome', 'ci', '.'],
]
RUST = [
    ['cargo', 'fmt', '--all', '--check'],
    ['cargo', 'fmt', '--manifest-path', 'app/src-tauri/Cargo.toml', '--check'],
    ['cargo', 'test', '--manifest-path', 'app/src-tauri/Cargo.toml', '--locked', '--lib', 'core::', '--', THREADS],
    ['cargo', 'clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings'],
    ['cargo', 'test', '--workspace', '--locked', '--no-fail-fast', '--', THREADS],
    # Keep this unlocked Cargo invocation last. --check only reads the tracked TypeScript.
    ['cargo', 'run', '-q', '-p', 'xtask', '--', 'gen-ts', '--check'],
]
FRONTEND = [['pnpm', '--filter', 'app', stage] for stage in ('typecheck', 'test', 'build')]
E2E = [['pnpm', '--filter', 'app', 'exec', 'playwright', 'test']]


def relay(selector, pipe, *, final=False):
    """Forward complete lines live, including partial last lines, in the original stream."""
    target, pending = selector.get_key(pipe).data

    def flush():
        pending.seek(0)
        shutil.copyfileobj(pending, target)
        target.flush()
        pending.seek(0)
        pending.truncate()

    # After exit drain at most one full pipe. A descendant may still hold a writer.
    remaining = fcntl.fcntl(pipe, fcntl.F_GETPIPE_SZ) if final else 65536
    while remaining and (chunk := pipe.read(min(remaining, 65536))):
        remaining -= len(chunk)
        end = chunk.rfind(b'\n') + 1
        if end:
            pending.write(chunk[:end])
            flush()
        pending.write(chunk[end:])
        if not final:
            return
    if pending.tell():
        pending.write(b'\n')
        flush()
    selector.unregister(pipe)
    pipe.close()
    pending.close()


def main():
    started = time.monotonic()
    failed = []
    interrupted = 0
    deadline = None

    def stop(signum, _frame):
        nonlocal interrupted, deadline
        interrupted = signum
        # The supervisor signalled the whole group. Drain cleanup logs before its 5s kill.
        deadline = time.monotonic() + 4

    for signum in (signal.SIGINT, signal.SIGTERM):
        signal.signal(signum, stop)

    def log(event, command):
        print(f'[check +{time.monotonic() - started:.3f}s] {event} {" ".join(command)}',
              file=sys.stderr, flush=True)

    def run(*groups):
        ready = deque(iter(group) for group in groups)
        running = {}
        with selectors.DefaultSelector() as output, ExitStack() as streams:
            try:
                while ready or running:
                    if deadline is not None and time.monotonic() >= deadline:
                        break
                    while ready and not interrupted:
                        group = ready.popleft()
                        command = next(group, None)
                        if not command:
                            continue
                        log('start', command)
                        if interrupted:  # A blocked output stream can outlast cancellation.
                            break
                        try:
                            child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0)
                        except OSError as error:
                            log(f'launch failed ({error})', command)
                            failed.append(command)
                            ready.append(group)
                            continue
                        running[child] = group
                        if interrupted:  # Popen may have missed the group signal while spawning.
                            child.send_signal(interrupted)
                        for pipe, target in ((child.stdout, sys.stdout.buffer), (child.stderr, sys.stderr.buffer)):
                            os.set_blocking(pipe.fileno(), False)
                            # Only a long unfinished line spills to a private anonymous file.
                            pending = streams.enter_context(tempfile.SpooledTemporaryFile(max_size=65536))
                            streams.enter_context(pipe)
                            output.register(pipe, selectors.EVENT_READ, (target, pending))
                    if not running:
                        break
                    for key, _ in output.select(0.05):
                        relay(output, key.fileobj)
                    for child in list(running):
                        if child.poll() is None:
                            continue
                        for pipe in (child.stdout, child.stderr):
                            if not pipe.closed:
                                relay(output, pipe, final=True)
                        log(f'exit {child.returncode}', child.args)
                        if child.returncode:
                            failed.append(child.args)
                        ready.append(running.pop(child))
            finally:
                # The outer supervisor also signals and cleans up the entire group under its lock.
                for child in running:
                    child.kill()
                for child in running:
                    child.wait()

    run(BEFORE)
    # Vitest's explicit fixture update writes review-contract.json, included by Rust.
    limited = os.environ.get('DEVBOX_VERIFY_MEMORY_ENFORCED') == '1'
    if limited and os.environ.get('UPDATE_REVIEW_CONTRACT') != '1':
        run(RUST, FRONTEND)
    else:
        run(RUST + FRONTEND)
    run(E2E)
    for command in BEFORE + RUST + FRONTEND + E2E:
        if command in failed:
            print('Failed:', *command, file=sys.stderr)
    return 128 + interrupted if interrupted else int(bool(failed))


if __name__ == '__main__':
    sys.exit(main())
