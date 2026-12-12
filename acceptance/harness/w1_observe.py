"""Evidence and timing of the owned Windows run."""
import contextlib
import json
import os
import stat
import re
import sqlite3
import urllib.parse
import threading
import time
from common import redact
from pathlib import Path, PurePosixPath


CONTROL_FILE = re.compile(r'([0-9A-Za-z_-]+)\.(assigned\.json|grant\.json|closed\.json|emptied\.json|holder-ready)')
WINDOWS_PATH = re.compile(r'([A-Za-z]):\\([^\x00]*)')
TIMEOUTS = {'start': 210, 'assigned': 35, 'assignedBound': 60, 'probeWatch': 240, 'release': 70, 'releaseBound': 120, 'closedAfterEnd': 30}
ORPHAN_SECONDS = 20  # s7w1a sleeps 20 s (fixture W1_TASKS)
LIVE = ('starting', 'running', 'restarting')
# Ruling 147: the attempt phases (windows_copy_store.rs:70-86) that keep the copy reader while the orphan runs; `closed`
# (store::observed_closed, after the receipt) and `revoked` (a command denied) are not among them.
READER_KEPT = ('intent', 'assigned', 'committed')
# The owned accept instance's data dir (system.info dataDir, wsl-owned instance_proof); its DB is devbox.db (core paths.rs:92).
ACCEPT_DATA = '.local/share/devbox/accept'
# I3: the W1-F watcher samples every 250 ms; the matrix bound (W1 (바), "every 500 ms") is the largest gap allowed.
# 3600 s is the watcher's own upper bound, above the W1-AB..W1-F worst case (about 2100 s of start and wait bounds).
WATCH = {'intervalMs': 250, 'boundMs': 500, 'seconds': 3600, 'firstSample': 60}


def exit_code(run):
    """Run.exit is an ExitRecord {attemptId, code, signal?, endedMs, by} (crates/runtime/src/exit_record.rs:32)."""
    record = run.get('exit') if isinstance(run, dict) else None
    return record.get('code') if isinstance(record, dict) else None


def log_epoch(ts):
    """LogLine.ts as epoch seconds, or None when it is not ISO-8601."""
    from datetime import datetime
    try:
        return datetime.fromisoformat(str(ts).replace('Z', '+00:00')).timestamp()
    except ValueError:
        return None


def drvfs(windows_path):
    """`C:\\a\\b` -> `/mnt/c/a/b` (default automount root); no `..`, no other form."""
    match = WINDOWS_PATH.fullmatch(str(windows_path))
    if not match:
        raise ValueError('Windows drive path required')
    parts = [p for p in match.group(2).split('\\') if p]
    if '..' in parts or '.' in parts:
        raise ValueError('Windows path must not contain . or ..')
    return Path(str(PurePosixPath('/mnt', match.group(1).lower(), *parts)))


def run_token(windows_root):
    """The run token of the owned Windows copy root `C:\\dev\\devbox-s7-accept-<token>`, the console-windows nonce.

    It matches processes whose command line names the copy root in plain text. The holder starts with
    -EncodedCommand, so holders are verified by the assignment, holder-ready marker and encoded command."""
    match = re.fullmatch(r'C:\\dev\\devbox-s7-accept-([0-9a-z-]{6,64})', str(windows_root or ''))
    if not match:
        raise ValueError('Owned Windows copy root required')
    return match.group(1)


def control_dir(run, windows_root):
    """`<base>\\files` is runtime.get windows.directory; the private control dir is `<base>\\control`."""
    directory = (run.get('windows') or {}).get('directory')
    if not directory or not directory.startswith(windows_root + '\\') or not directory.endswith('\\files'):
        return None
    return drvfs(directory[:-len('\\files')]) / 'control'


class ControlWatch:
    """Every 100 ms, names and mtimes of the run's control files (read-only drvfs listing)."""

    def __init__(self, directory, clock=time, interval=0.1):
        self.directory, self.clock, self.interval = Path(directory), clock, interval
        self.seen = {}
        self.assigned = {}
        self.stop = threading.Event()
        threading.Thread(target=self._loop, daemon=True).start()

    def _loop(self):
        while not self.stop.is_set():
            self.sample()
            self.stop.wait(self.interval)

    def sample(self):
        try:
            entries = list(self.directory.iterdir()) if self.directory.is_dir() and not self.directory.is_symlink() else []
        except OSError:
            entries = []
        now = self.clock.monotonic()
        for entry in entries:
            match = CONTROL_FILE.fullmatch(entry.name)
            if not match or entry.is_symlink():
                continue
            key = (match.group(1), match.group(2))
            if key not in self.seen:
                try:
                    self.seen[key] = {'firstSeen': now, 'mtime': entry.stat().st_mtime}
                except OSError:
                    continue
            if match.group(2) == 'assigned.json' and match.group(1) not in self.assigned:
                try:
                    value = json.loads(entry.read_text(encoding='utf-8-sig'))
                    self.assigned[match.group(1)] = {'pid': int(value['pid']), 'creationTime': str(int(value['creationTime'])),
                                                     'runId': value.get('runId')}
                except (OSError, ValueError, KeyError):
                    pass

    def first(self, kind, nonce=None):
        """The earliest firstSeen of kind; with nonce, of that nonce's file only (Ruling 147: every run of the owned copy
        shares this control dir). The listing is copied first: the watcher thread adds to it."""
        times = [row['firstSeen'] for (n, name), row in list(self.seen.items()) if name == kind and (nonce is None or n == nonce)]
        return min(times) if times else None

    def nonce_for(self, run_id):
        """The nonce whose parsed assigned.json names run_id (the first seen), else None."""
        if run_id is None:
            return None
        return next((nonce for nonce, row in list(self.assigned.items()) if row.get('runId') == run_id), None)

    def result(self, since):
        self.stop.set()
        rel = lambda t: None if t is None else round(t - since, 3)
        return {'files': [{'nonce': n, 'kind': k, 'afterSendSeconds': rel(v['firstSeen']), 'mtime': v['mtime']} for (n, k), v in sorted(self.seen.items())],
                'assignments': dict(self.assigned)}



def holder_proof(directory, run_id, attempt_id):
    """Bind the only assignment for this task to the holder's own ready marker."""
    directory = Path(directory)
    if directory.is_symlink() or not directory.is_dir() or directory.resolve() != directory:
        return None

    def read(path):
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), 'rb') as stream:
            if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
                raise ValueError('control file is not regular')
            data = stream.read(16385)
            if len(data) > 16384:
                raise ValueError('oversized control file')
            return json.loads(data.decode('utf-8-sig'))

    def valid_identity(value):
        return (type(value.get('pid')) is int and 0 < value['pid'] <= 0xffffffff
                and type(value.get('sessionId')) is int and 0 <= value['sessionId'] <= 0xffffffff
                and isinstance(value.get('creationTime'), str) and re.fullmatch('[1-9][0-9]{0,19}', value['creationTime'])
                and int(value['creationTime']) <= 0xffffffffffffffff
                and isinstance(value.get('sid'), str) and re.fullmatch(r'S-1-(?:[0-9]+-)*[0-9]+', value['sid']))

    matches = []
    for path in directory.iterdir():
        if path.name.endswith('.assigned.json'):
            value = read(path)
            if not isinstance(value, dict):
                return None
            if value.get('runId') == run_id:
                matches.append((path.name.removesuffix('.assigned.json'), value))
    if len(matches) != 1:
        return None
    nonce, assigned = matches[0]
    if (not re.fullmatch('[0-9a-f]{32}', nonce) or not attempt_id or assigned.get('attemptId') != attempt_id
            or assigned.get('nonce') != nonce or assigned.get('jobName') != 'Local\\Devbox.Observe.' + nonce
            or not valid_identity(assigned) or os.path.lexists(directory / (nonce + '.closed.json'))
            or os.path.lexists(directory / (nonce + '.emptied.json'))):
        return None
    holder = read(directory / (nonce + '.holder-ready'))
    if (not isinstance(holder, dict) or set(holder) != {'nonce', 'pid', 'creationTime', 'sid', 'sessionId'}
            or not valid_identity(holder) or holder['pid'] == assigned['pid']
            or any(holder[k] != assigned[k] for k in ('nonce', 'sid', 'sessionId'))):
        return None
    files = directory.parent / 'files'
    if files.is_symlink() or not files.is_dir():
        return None
    child = read(files / ('.s7w1h-' + nonce + '.json'))
    if (not isinstance(child, dict) or set(child) != {'nonce', 'pid', 'creationTime', 'parent'}
            or child['parent'] != assigned['pid'] or child['nonce'] != nonce
            or not valid_identity(dict(child, sid=assigned['sid'], sessionId=assigned['sessionId']))
            or child['pid'] in (assigned['pid'], holder['pid'])):
        return None
    return assigned, holder, child


def first_of(watch, kind, nonce):
    """W1-AB: watch.first for this run's nonce only; None without a nonce (never another run's file)."""
    return None if nonce is None else watch.first(kind, nonce)


def accept_db(m, home=None):
    """Ruling 147: the owned accept instance DB, `<home>/.local/share/devbox/accept/devbox.db`, that read_phase reads. Its
    folder must be one the fixture proved absent before the run (m['absentBefore'], so this run's), a real directory, and
    the DB a regular file; neither may be a symlink."""
    folder = Path(Path.home() if home is None else home) / ACCEPT_DATA
    db = folder / 'devbox.db'
    listed = m.get('absentBefore')
    if not isinstance(listed, list) or str(folder) not in listed:
        raise ValueError('The accept data folder was not proved absent before the run: ' + str(folder))
    if folder.is_symlink() or not folder.is_dir():
        raise ValueError('The accept data folder is not a real directory: ' + str(folder))
    if db.is_symlink() or not db.is_file():
        raise ValueError('The accept DB is not a regular file: ' + str(db))
    return db


def open_ro(db):
    """The only way this module opens the accept DB: a `mode=ro` URI, so SQLite refuses every write (Ruling 147)."""
    return sqlite3.connect('file:' + urllib.parse.quote(str(db)) + '?mode=ro', uri=True, timeout=1)


def read_phase(db, nonce):
    """The phase of nonce's attempt row (runtime_windows_attempts, windows_copy_store.rs:15-18: intent, assigned, committed,
    revoked or closed, :70-86), or None. One SELECT on an open_ro connection, closed at once; never a write or a PRAGMA."""
    with contextlib.closing(open_ro(db)) as connection:
        row = connection.execute('SELECT phase FROM runtime_windows_attempts WHERE nonce = ?', (nonce,)).fetchone()
    return None if row is None else row[0]


class PhaseWatch:
    """W1-AB (Ruling 147): every 250 ms, once nonce_of() names the run's nonce, its attempt phase read(nonce) from the owned
    accept DB ({'t', 'phase'}); an error is a row too ({'t', 'error': type name}) and the loop goes on."""

    def __init__(self, nonce_of, read, clock=time, interval=0.25):
        self.nonce_of, self.read, self.clock, self.interval = nonce_of, read, clock, interval
        self.rows = []
        self.stop = threading.Event()
        threading.Thread(target=self._loop, daemon=True).start()

    def _loop(self):
        while not self.stop.is_set():
            self.sample()
            self.stop.wait(self.interval)

    def sample(self):
        started = round(self.clock.monotonic(), 3)
        try:
            nonce = self.nonce_of()
            if nonce is not None:
                self.rows.append({'t': started, 'phase': self.read(nonce)})
        except Exception as error:
            self.rows.append({'t': started, 'error': type(error).__name__})

    def saw(self, phase):
        return any('phase' in row and row['phase'] == phase for row in list(self.rows))

    def result(self):
        self.stop.set()
        return list(self.rows)


def kept_before_close(phases):
    """The t of every error-free intent, assigned or committed row before the first closed row (by list order)."""
    first = next((i for i, row in enumerate(phases) if row.get('phase') == 'closed'), len(phases))
    return [row['t'] for row in phases[:first] if 'error' not in row and row.get('phase') in READER_KEPT]


def ga_verdict(states, phases, start_ref, emptied, deny, final, orphan=ORPHAN_SECONDS, bound=TIMEOUTS['closedAfterEnd'], need=20):
    """W1 (가) (Ruling 147; plan 10: the reader is kept while the orphan runs, then the receipt and the close), pure. With
    window_end = start_ref + orphan - 1: every state sample up to window_end is live; at least `need` error-free phase rows
    up to window_end, each intent, assigned or committed, one committed; one such row at or after window_end, before the
    first closed row (keptAtWindowEnd, review r2 F1); the receipt; the first closed phase within [window_end, start_ref +
    orphan + bound]; no deny marker; exit 0. A None start_ref fails every timed check. Attempt phases only move forward
    (windows_copy_store.rs: commit 382-395, revoke/seal 280-281 and 407-410, observed_closed 427-433; no delete), so that one
    row proves the reader was not closed at any time up to window_end, whatever happened to the samples before it."""
    final = final or {}
    end = None if start_ref is None else start_ref + orphan - 1
    run = [] if end is None else [row for row in states if row['t'] <= end]
    kept = [] if end is None else [row for row in phases if 'error' not in row and row['t'] <= end]
    closed = next((row['t'] for row in phases if row.get('phase') == 'closed'), None)
    verdict = {'keptRun': bool(run) and all(row['state'] in LIVE for row in run),
               'keptReader': (len(kept) >= need and all(row['phase'] in READER_KEPT for row in kept)
                              and any(row['phase'] == 'committed' for row in kept)),
               'keptAtWindowEnd': end is not None and any(t >= end for t in kept_before_close(phases)),
               'receipt': emptied is not None,
               'closedAfter': end is not None and closed is not None and end <= closed <= start_ref + orphan + bound,
               'noDenyMarker': deny is None,
               'exitedZero': final.get('state') == 'exited' and exit_code(final) == 0}
    verdict['pass'] = start_ref is not None and all(verdict.values())
    return verdict


def na_verdict(phases, emptied, deny, final):
    """W1 (나) (Ruling 147), pure: the receipt, a closed attempt phase, no deny marker, exit 0."""
    final = final or {}
    verdict = {'receipt': emptied is not None, 'closed': any(row.get('phase') == 'closed' for row in phases), 'noDenyMarker': deny is None,
               'exitedZero': final.get('state') == 'exited' and exit_code(final) == 0}
    verdict['pass'] = all(verdict.values())
    return verdict


def phase_evidence(rows):
    """Compact PhaseWatch evidence: the row and error counts, the first row of each phase change in order, and (review r2 F1)
    the t of the last kept row before the first closed and of the error rows (the first 100), so a masked stretch shows."""
    changes = []
    for row in rows:
        if 'phase' in row and (not changes or changes[-1]['phase'] != row['phase']):
            changes.append(row)
    kept, errors = kept_before_close(rows), [row['t'] for row in rows if 'error' in row]
    return {'phaseSamples': len(rows), 'phaseErrors': len(errors), 'phaseTransitions': changes,
            'lastKeptBeforeClose': kept[-1] if kept else None, 'phaseErrorTimes': errors[:100]}


def service_copies_closed(db, run_ids):
    """Every stopped service must have released its own copy before teardown."""
    with contextlib.closing(open_ro(db)) as connection:
        return bool(run_ids) and all(
            connection.execute('SELECT state FROM runtime_windows_readers WHERE run_id=?', (run_id,)).fetchall() == [('closed',)]
            for run_id in run_ids
        )


def held_attempt(db, run_id, attempt_id, nonce):
    """Only one committed Windows reader may account for probes during W1-H."""
    with contextlib.closing(open_ro(db)) as connection:
        rows = connection.execute(
            "SELECT r.run_id,a.attempt_id,a.nonce,r.state FROM runtime_windows_attempts a "
            "JOIN runtime_windows_readers r ON a.launch_id=r.launch_id WHERE a.phase='committed' LIMIT 2"
        ).fetchall()
    return rows == [(run_id, attempt_id, nonce, 'sealed')]


def console_analysis(samples, bound=WATCH['boundMs']):
    """I3: the achieved interval (largest gap by the watcher's own clock), skipped samples, and every console window that
    appeared after the first sample (the baseline, taken before any W1 run started), by window handle and PID."""
    pairs = list(zip(samples, samples[1:]))
    gaps = [round(b['ms'] - a['ms'], 1) for a, b in pairs]
    skipped = sum(1 for a, b in pairs if b['i'] != a['i'] + 1) + (1 if samples and samples[0]['i'] != 0 else 0)
    key = lambda w: (w.get('hwnd'), w.get('pid'))
    baseline = [dict(w) for w in samples[0]['windows']] if samples else []
    known, new = {key(w) for w in baseline}, []
    for row in samples[1:]:
        for window in row['windows']:
            if key(window) not in known:
                known.add(key(window))
                new.append(dict(window, firstMs=row['ms']))
    return {'samples': len(samples), 'achievedIntervalMs': max(gaps) if gaps else None, 'overBound': sum(1 for g in gaps if g > bound),
            'skipped': skipped, 'boundMs': bound, 'firstMs': samples[0]['ms'] if samples else None, 'lastMs': samples[-1]['ms'] if samples else None,
            'baseline': baseline[:100], 'newWindows': new[:200]}


def console_part(analysis):
    """W1-F (a). Any console window that appeared during the run fails it, whoever owns it (recorded in newWindows; the
    review's second option, instead of ancestry from the run's root PID). None appearing proves it only with at least
    two samples, no gap over the bound, no skipped or cut sample and the watcher still alive at the end; else None."""
    if analysis['newWindows']:
        return False
    if (analysis['samples'] < 2 or analysis['achievedIntervalMs'] is None or analysis['achievedIntervalMs'] > analysis['boundMs']
            or analysis['skipped'] or analysis.get('badLines') or not analysis.get('aliveAtEnd')):
        return None
    return True


class ConsoleWatch:
    """I3: W1-F's console windows from one long-lived watcher (win.console_watch) instead of one PowerShell per sample.
    The constructor waits for the first sample, the baseline, before any W1 run starts."""

    def __init__(self, process, first=WATCH['firstSample']):
        self.process, self.done = process, None
        try:
            process.read_json(0, first)
        except Exception:
            process.close()
            raise

    def result(self):
        if self.done is None:
            alive = self.process.child.poll() is None  # before close(), which ends it
            code = self.process.close()
            lines = list(self.process.lines)
            samples, bad = [], 0
            for line in lines:
                try:
                    value = json.loads(line)
                    if type(value.get('i')) is not int or not isinstance(value.get('ms'), (int, float)) or not isinstance(value.get('windows'), list):
                        raise ValueError(line[:80])
                    samples.append(value)
                except (ValueError, AttributeError):
                    bad += 1
            analysis = console_analysis(samples)
            analysis.update(aliveAtEnd=alive, badLines=bad, exit=code, stderr=redact(list(self.process.stderr)[-20:], tail=None))
            analysis['part'] = console_part(analysis)
            self.done = analysis
        return self.done

    def close(self):
        self.result()


def probe_starts(rows):
    """Distinct Windows process creation times in seconds. Keep reused PIDs distinct."""
    starts = set()
    for row in rows:
        pid, creation = row.get('pid'), row.get('creation')
        if type(pid) is not int or pid <= 0 or not isinstance(creation, str) or not re.fullmatch('[1-9][0-9]{0,19}', creation):
            raise ValueError('invalid probe identity')
        starts.add((pid, int(creation)))
    return sorted(created / 10_000_000 for _, created in starts)


def spaced(starts, low=50, high=70, need=3):
    gaps = [round(b - a, 3) for a, b in zip(starts, starts[1:])]
    return len(starts) >= need and all(low <= g <= high for g in gaps[:need - 1]), gaps


class Background:
    def __init__(self, function):
        self.result = self.error = None
        self.done = threading.Event()
        threading.Thread(target=self._run, args=(function,), daemon=True).start()

    def _run(self, function):
        try:
            self.result = function()
        except Exception as error:
            self.error = {'type': type(error).__name__, 'code': getattr(error, 'code', None), 'message': str(error)[:600]}
        finally:
            self.done.set()
