"""One instruction after a proven idle stop, in the private conversation box."""
from contextlib import closing, contextmanager
import os
import signal
import sqlite3
import time

from conversation_box import LIMIT, Stop, require, until

LIMIT_SECONDS = 240


@contextmanager
def poll_deadline(seconds=5):
    # WSL, single interactive thread. Interrupt even a blocked RPC (normally up to 120 s).
    def expired(*_):
        raise Stop('timeout')

    start = time.monotonic()

    def checkpoint(renew=False):
        nonlocal start
        now = time.monotonic()
        require(now - start < seconds, 'timeout')
        if renew:
            start = now
            signal.setitimer(signal.ITIMER_REAL, seconds)

    previous = signal.signal(signal.SIGALRM, expired)
    try:
        checkpoint(renew=True)
        yield checkpoint
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


def configure_rest(box):
    path = box.root / 'config/devbox/config.toml'
    require(path.resolve() == path and path.is_file(), 'folder')
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_APPEND | os.O_NOFOLLOW), 'w') as config:
        print('\n[conversations]\nidle_stop_minutes = 1', file=config)


def rested(journey):
    chat = journey.snapshot(allow_off=True)
    if not chat or chat['process'] != 'off':
        return False
    with closing(sqlite3.connect(journey.box.db.as_uri() + '?mode=ro', uri=True)) as db:
        row = db.execute("SELECT json_type(body,'$.idleStopped') FROM agents_chats WHERE id=?",
                         (journey.task,)).fetchone()
    return row == ('true',) and not journey.box.scopes(journey.task)


def rest(journey, times):
    require(journey.counts[journey.tool] < LIMIT[journey.tool], 'budget')
    journey.open(True)
    journey.check_history()
    with poll_deadline(LIMIT_SECONDS):
        until(lambda: rested(journey), delay=.5, timeout=LIMIT_SECONDS)
    answer = journey.send('rest', '아무 작업도 하지 말고 첫 표식만 답하세요.', wake=times)
    require(answer.strip() == journey.marker, 'marker')
    version = until(lambda: journey.box.opened_version(journey.task), timeout=7, why='version')
    require(version == journey.version, 'version')
    journey.verify()
    journey.verify_timeline()
    journey.close()
