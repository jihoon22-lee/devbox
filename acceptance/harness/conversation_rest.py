"""One instruction after a proven idle stop, in the private conversation box."""
from contextlib import closing, contextmanager
import os
from pathlib import Path
import signal
import sqlite3

from conversation_box import LIMIT, Stop, require, until

LIMIT_SECONDS = 240
PROC = Path('/proc')


@contextmanager
def poll_deadline(seconds):
    # WSL, single interactive thread. Interrupt even a blocked RPC.
    def expired(*_):
        raise Stop('timeout')

    previous = signal.signal(signal.SIGALRM, expired)
    try:
        signal.setitimer(signal.ITIMER_REAL, seconds)
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


def configure_rest(box):
    path = box.root / 'config/devbox/config.toml'
    require(path.resolve() == path and path.is_file(), 'folder')
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_APPEND | os.O_NOFOLLOW), 'w') as config:
        print('\n[conversations]\nidle_stop_minutes = 1', file=config)


def processes():
    # No command lines or environment. Fields 4, 5 and 22 follow the final
    # parenthesis of comm, which may itself contain spaces and parentheses.
    current = {}
    for folder in PROC.iterdir():
        if not folder.name.isdecimal():
            continue
        try:
            fields = (folder / 'stat').read_bytes().rsplit(b')', 1)[1].split()
        except (FileNotFoundError, ProcessLookupError):
            continue
        current[int(folder.name)] = (int(fields[19]), int(fields[1]), int(fields[2]))
    return current


class Originals:
    def __init__(self, journey):
        with closing(sqlite3.connect(journey.box.db.as_uri() + '?mode=ro', uri=True)) as db:
            row = db.execute("""SELECT json_extract(body,'$.toolProcess[0]'),
                                       json_extract(body,'$.toolProcess[1]')
                                FROM agents_chats WHERE id=?""", (journey.task,)).fetchone()
        require(row and all(type(n) is int and n > 0 for n in row), 'running')
        tool, started = row
        current = processes()
        require(tool in current and current[tool][0] == started, 'running')
        # The tool is a direct child of the host. Both lead their own groups.
        host = current[tool][1]
        require(host in current and 0 < current[host][0] <= started and host != tool, 'running')
        self.leaders = {tool: started, host: current[host][0]}
        scopes = journey.box.scopes(journey.task)
        require(len(scopes) == 1, 'running')
        for pid in self.leaders:
            require(current[pid][2] == pid, 'running')
            cgroup = (PROC / str(pid) / 'cgroup').read_text()
            require(any(scopes[0] in line.split('/') for line in cgroup.splitlines()), 'running')
        self.seen = set()
        self.observe(current)

    def observe(self, current):
        # A numeric group can be reused once the original group is empty.
        groups = {pid for pid, start in self.leaders.items()
                  if pid not in current or current[pid][0] == start}
        for pid, (start, _, group) in current.items():
            if group in groups:
                require(start > 0, 'running')
                self.seen.add((pid, start))


def rested(journey, originals):
    chat = journey.snapshot(allow_off=True)
    current = processes()
    originals.observe(current)
    if not chat or chat['process'] != 'off':
        return False
    with closing(sqlite3.connect(journey.box.db.as_uri() + '?mode=ro', uri=True)) as db:
        row = db.execute("SELECT json_type(body,'$.idleStopped') FROM agents_chats WHERE id=?",
                         (journey.task,)).fetchone()
    if row != ('true',) or journey.box.scopes(journey.task):
        return False
    require(not any(pid in current and current[pid][0] == start for pid, start in originals.seen), 'running')
    return True


def rest(journey, times):
    require(journey.counts[journey.tool] < LIMIT[journey.tool], 'budget')
    journey.open(True)
    journey.check_history()
    with poll_deadline(LIMIT_SECONDS):
        originals = Originals(journey)
        until(lambda: rested(journey, originals), delay=.5, timeout=LIMIT_SECONDS)
    answer = journey.send('rest', '아무 작업도 하지 말고 첫 표식만 답하세요.', wake=times)
    require(answer.strip() == journey.marker, 'marker')
    version = until(lambda: journey.box.opened_version(journey.task), timeout=7, why='version')
    require(version == journey.version, 'version')
    journey.verify()
    journey.verify_timeline()
    journey.close()
