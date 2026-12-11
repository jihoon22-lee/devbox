from pathlib import Path
import hashlib
import sqlite3
import update_fixture
from test_s7_support import B_SHA, FakeClock, FakeTmux


def make_attempts(db, rows, wal=False):
    """A sqlite DB with the product's runtime_windows_attempts table (windows_copy_store.rs:15-18) and (nonce, phase) rows;
    the open writer is returned. wal: the product's journal mode (core db.rs:269), its writer kept open as the daemon does."""
    connection = sqlite3.connect(db)
    if wal:
        connection.execute('PRAGMA journal_mode=WAL')
    connection.execute('CREATE TABLE runtime_windows_attempts (nonce TEXT PRIMARY KEY, launch_id TEXT NOT NULL, attempt_id TEXT NOT NULL, '
                       'phase TEXT NOT NULL, body TEXT NOT NULL, UNIQUE(launch_id,attempt_id))')
    set_phases(connection, rows)
    return connection


def set_phases(connection, rows):
    connection.executemany('INSERT OR REPLACE INTO runtime_windows_attempts VALUES (?, ?, ?, ?, ?)', [(n, 'l-' + n, 'a-' + n, p, '{}') for n, p in rows])
    connection.commit()


class DrivenClock(FakeClock):
    """W1.ab_g on fakes: sleep plays the scripted product's due events, then samples every registered watcher in order."""

    def __init__(self):
        super().__init__()
        self.events, self.watchers = [], []

    def sleep(self, seconds):
        self.now += seconds
        due = sorted((e for e in self.events if e[0] <= self.now), key=lambda e: e[0])
        self.events = [e for e in self.events if e[0] > self.now]
        for _, play in due:
            play()
        for watcher in self.watchers:
            if not watcher.stop.is_set():
                watcher.sample()


class Driven:
    """A watcher that only DrivenClock.sleep samples: its own thread returns at once, so no real cadence races the test."""

    def __init__(self, *args):
        super().__init__(*args)
        self.clock.watchers.append(self)

    def _loop(self):
        pass


RUN_8AD0_CLAUDE = ['  code.claude.com/docs/en/changelog for details',
    '',
    '⚠ Your login expires in 2 days · run /login to renew',
    '',
    '  Get to finished work sooner with Opus 5.5. Switch anytime with /model.',
    '',
    '',
    '',
    '',
    '',
    '',
    '',
    '',
    '· Befuddling… (0s)',
    '                                                                                                                                                                                    ◐ medium · /effort',
    '────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────',
    '❯\xa0',
    '────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────',
    '',
    '  ⏵⏵ auto mode on (shift+tab to cycle) · ← for agents']


LOGIN_WARNING = '⚠ Your login expires in 2 days · run /login to renew'


class CodexTmux(FakeTmux):
    """A codex-like composer on a virtual clock (D2). Text that arrives within `window` seconds of an Escape loses its first
    character, as codex 0.172.0 did 4-8 ms after one. Enter submits the composer; C-u clears it."""

    PLACEHOLDER = 'Ask Codex to do anything'

    def __init__(self, clock, composer='', window=0.05, spinner=False, transcript=('\u203a Reply with OK and stop.', '\u2022 OK')):
        super().__init__()
        self.clock, self.composer, self.window, self.spinner = clock, composer, window, spinner
        self.transcript, self.escaped, self.submitted, self.times, self.captures = list(transcript), None, [], [], 0

    def __call__(self, argv, capture_output=True, timeout=10):
        sub = argv[3]
        self.times.append((self.clock.now, sub, argv[-1]))
        if sub == 'send-keys' and '-l' in argv:
            text = argv[-1]
            if self.escaped is not None and self.clock.now - self.escaped < self.window:
                text = text[1:]
            self.composer += text
        elif sub == 'send-keys':
            key = argv[-1]
            if key == 'Escape':
                self.escaped = self.clock.now
            elif key == 'Enter':
                self.submitted.append(self.composer)
                self.transcript.append('\u203a ' + self.composer)
                self.composer = ''
            elif key == 'C-u':
                self.composer = ''
        elif sub == 'capture-pane':
            self.captures += 1
        popup = ['\u203a %s  exit Codex' % self.composer, ''] if self.composer == '/quit' else []
        tail = ['  frame %d' % self.captures] if self.spinner else []
        self.screen = '\n'.join(self.transcript + [''] + popup + ['\u203a ' + (self.composer or self.PLACEHOLDER), '', '  gpt \u00b7 status line'] + tail) + '\n'
        return super().__call__(argv, capture_output, timeout)

    def keys(self):
        return [call[-1] for call in self.sent() if call[0] == 'send-keys']


def release_fixture(tmp, source=B_SHA, baseline='1.0.1', candidate='1.0.1', data=b'accept installer bytes'):
    installer = Path(tmp) / 'Devbox Accept_setup.exe'
    installer.write_bytes(data)
    return update_fixture.build_fixture(Path(tmp) / 'update', source, installer, hashlib.sha256(data).hexdigest(), baseline, candidate)


class UpdateApp:
    """The app's update service as the five commands see it (service.rs, install.rs), for drive_update and the run."""

    def __init__(self, version='1.0.1', enabled=True, phase='idle', blocked=None, target='1.0.1', download_polls=2):
        self.snapshot = {'enabled': enabled, 'disabledReason': None if enabled else 'channel', 'phase': phase, 'generation': 0, 'revision': 0,
                         'currentVersion': version, 'availableVersion': None, 'receivedBytes': 0, 'totalBytes': None, 'error': None, 'nextAction': 'check'}
        self.blocked, self.target, self.download_polls, self.calls, self.ticket, self.exited = blocked, target, download_polls, [], None, False

    def bump(self, **values):
        self.snapshot.update(values, generation=self.snapshot['generation'] + 1, revision=self.snapshot['revision'] + 1)

    def __call__(self, command, **integers):
        self.calls.append((command, integers))
        snapshot = self.snapshot
        if self.exited:
            raise RuntimeError('The owned debug port is not listening')
        if command == 'update_status':
            if snapshot['phase'] == 'checking':
                snapshot.update(phase='available', availableVersion=self.target, totalBytes=22, nextAction='download', revision=snapshot['revision'] + 1)
            elif snapshot['phase'] == 'downloading':
                self.download_polls -= 1
                if self.download_polls <= 0:
                    snapshot.update(phase='ready', receivedBytes=22, nextAction='install', revision=snapshot['revision'] + 1)
        elif command == 'update_check':
            if snapshot['enabled'] and snapshot['phase'] in ('idle', 'failed', 'available'):
                self.bump(phase='checking', nextAction='cancel', availableVersion=None)
        elif command == 'update_download':
            if integers.get('Generation') != snapshot['generation']:
                return {'ok': False, 'label': 'main', 'error': 'staleOperation'}
            self.bump(phase='downloading', nextAction='cancel')
        elif command == 'update_install_summary':
            snapshot['revision'] += 1
            self.ticket = None if self.blocked else snapshot['revision']
            return {'ok': True, 'label': 'main', 'value': {'generation': integers.get('Generation'), 'confirmationId': self.ticket, 'version': self.target,
                                                           'nativeActive': 0 if not self.blocked else 1, 'blocked': self.blocked}}
        elif command == 'update_install_confirm':
            if integers.get('Generation') != snapshot['generation'] or integers.get('ConfirmationId') != self.ticket or snapshot['phase'] != 'ready':
                return {'ok': False, 'label': 'main', 'error': 'staleOperation'}
            self.bump(phase='installing', nextAction='cancel')
        return {'ok': True, 'label': 'main', 'value': dict(snapshot)}
