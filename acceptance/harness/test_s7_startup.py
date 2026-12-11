import driver_windows
from test_s7_support import harness_readme
from pathlib import Path
from unittest.mock import patch
import agents_live
import contextlib
import driver
import json
import re
import shutil
import sqlite3
import tempfile
import threading
import time
import unittest
import urllib.parse
import validate
import w1_windows
from test_s7_agent_fakes import screen_pane
from test_s7_support import Fake, FakeClock, NONCE, answers
from test_s7_update_fakes import Driven, DrivenClock, LOGIN_WARNING, RUN_8AD0_CLAUDE, make_attempts, set_phases


class FixS85Round1(unittest.TestCase):
    """Ruling 147. D2: a committed attempt closes in the owned accept DB (store::observed_closed), not by <nonce>.closed.json,
    which only revoke_attempt writes (a deny-execution marker); every control file is this run's nonce's. D5: the seal runs
    after the instance proof, when the app's setup has written the unit files."""
    START = 2.0  # start_ref of the (가) timelines; window_end = START + ORPHAN_SECONDS - 1
    FILES = ('holder-ready', 'assigned.json', 'emptied.json', 'closed.json')

    @staticmethod
    def failed(verdict):
        return {name for name, ok in verdict.items() if name != 'pass' and not ok}

    def test_control_watch_filters_by_nonce(self):
        with tempfile.TemporaryDirectory() as tmp:
            for nonce, run in (('aaaa', 'r1'), ('bbbb', 'r2')):
                (Path(tmp) / (nonce + '.assigned.json')).write_text(json.dumps({'pid': 1, 'creationTime': '2', 'runId': run}))
            (Path(tmp) / 'cccc.assigned.json').write_text(json.dumps({'pid': 3, 'creationTime': '4'}))  # no runId
            (Path(tmp) / 'aaaa.emptied.json').write_text('{}')
            watch = w1_windows.ControlWatch(tmp, FakeClock())
            watch.stop.set()
            watch.sample()
            self.assertEqual((watch.nonce_for('r1'), watch.nonce_for('r2'), watch.nonce_for('zz'), watch.nonce_for(None)), ('aaaa', 'bbbb', None, None))
            self.assertIsNone(watch.first('emptied.json', 'bbbb'))
            self.assertIsNotNone(watch.first('emptied.json', 'aaaa'))
            self.assertIsNotNone(watch.first('emptied.json'))  # no nonce: any run's file, as W1-H and W1-F still read it
            self.assertIsNone(w1_windows.first_of(watch, 'emptied.json', None))  # W1-AB never falls back to another run's file
            self.assertIsNotNone(w1_windows.first_of(watch, 'emptied.json', 'aaaa'))

    def test_read_phase_is_read_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / 'a b#?c' / 'devbox.db'  # characters the file: URI must quote
            db.parent.mkdir()
            with contextlib.closing(make_attempts(db, [('n1', 'committed')], wal=True)):
                content = lambda: (db.read_bytes(), Path(str(db) + '-wal').read_bytes())
                before, opened, statements = content(), [], []
                real = sqlite3.connect

                def connect(*args, **kwargs):
                    opened.append((args, kwargs))
                    connection = real(*args, **kwargs)
                    connection.set_trace_callback(statements.append)
                    return connection
                with patch.object(w1_windows.sqlite3, 'connect', connect):
                    self.assertEqual(w1_windows.read_phase(db, 'n1'), 'committed')
                    self.assertIsNone(w1_windows.read_phase(db, 'zz'))
                self.assertEqual(opened, [(('file:' + urllib.parse.quote(str(db)) + '?mode=ro',), {'uri': True, 'timeout': 1})] * 2)
                self.assertEqual(statements, ["SELECT phase FROM runtime_windows_attempts WHERE nonce = 'n1'",
                                              "SELECT phase FROM runtime_windows_attempts WHERE nonce = 'zz'"])  # no PRAGMA, no write
                with contextlib.closing(w1_windows.open_ro(db)) as connection:
                    with self.assertRaises(sqlite3.OperationalError):
                        connection.execute("INSERT INTO runtime_windows_attempts VALUES ('n2', 'l', 'a', 'closed', '{}')")
                self.assertEqual(content(), before)  # the DB and its WAL are unchanged

    def test_accept_db_requires_the_owned_folder(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / 'home'
            folder = home / '.local/share/devbox/accept'
            owned = {'absentBefore': [str(home / '.config/devbox-accept'), str(folder)]}
            with self.assertRaisesRegex(ValueError, 'not a real directory'):
                w1_windows.accept_db(owned, home)
            folder.mkdir(parents=True)
            with self.assertRaisesRegex(ValueError, 'not a regular file'):
                w1_windows.accept_db(owned, home)  # the DB is missing
            (folder / 'devbox.db').write_bytes(b'')
            self.assertEqual(w1_windows.accept_db(owned, home), folder / 'devbox.db')
            for m in ({'absentBefore': [str(home / '.local/share/devbox')]}, {}, {'absentBefore': str(folder)}):
                with self.assertRaisesRegex(ValueError, 'not proved absent'):
                    w1_windows.accept_db(m, home)
            with self.assertRaisesRegex(ValueError, re.escape(str(Path.home() / '.local/share/devbox/accept'))):
                w1_windows.accept_db({'absentBefore': []})  # the default home; refused before anything is read
            (Path(tmp) / 'other.db').write_bytes(b'')
            (folder / 'devbox.db').unlink()
            (folder / 'devbox.db').symlink_to(Path(tmp) / 'other.db')
            with self.assertRaisesRegex(ValueError, 'not a regular file'):
                w1_windows.accept_db(owned, home)
            (Path(tmp) / 'real').mkdir()
            (Path(tmp) / 'real' / 'devbox.db').write_bytes(b'')
            shutil.rmtree(folder)
            folder.symlink_to(Path(tmp) / 'real')
            with self.assertRaisesRegex(ValueError, 'not a real directory'):
                w1_windows.accept_db(owned, home)

    def committed(self, phase='committed', step=0.25, until=21.0):
        return [{'t': self.START + step * i, 'phase': phase} for i in range(int(until / step) + 1)]

    def ga(self, states=None, phases=None, start_ref=START, emptied=START + 21.2, deny=None, final=None):
        """The passing (가) timeline unless overridden: starting at 0, running to 40; committed every 0.25 s from start_ref to
        start_ref + 21, then closed; the receipt at start_ref + 21.2; no deny marker; exit 0."""
        if states is None:
            states = [{'t': 0.0, 'state': 'starting'}] + [{'t': 0.5 * i, 'state': 'running'} for i in range(1, 81)]
        if phases is None:
            phases = self.committed() + [{'t': self.START + 21.25, 'phase': 'closed'}]
        return w1_windows.ga_verdict(states, phases, start_ref, emptied, deny, final or {'state': 'exited', 'exit': {'code': 0}})

    def test_ga_verdict(self):
        self.assertEqual(self.ga(), {'keptRun': True, 'keptReader': True, 'keptAtWindowEnd': True, 'receipt': True, 'closedAfter': True,
                                     'noDenyMarker': True, 'exitedZero': True, 'pass': True})
        closed = {'t': self.START + 21.25, 'phase': 'closed'}
        early = [dict(r, phase='closed') if r['t'] >= self.START + 10 else r for r in self.committed()] + [closed]
        rows = lambda n: [{'t': self.START + i, 'phase': 'committed'} for i in range(n)]  # one a second, all at or before window_end
        exits = [{'t': 0.0, 'state': 'starting'}] + [{'t': 0.5 * i, 'state': 'running' if 0.5 * i <= self.START + 5 else 'exited'} for i in range(1, 81)]
        late = {'t': self.START + 19.25, 'phase': 'committed'}  # after window_end: not one of the `need` rows
        # Round 2 (F1): keptAtWindowEnd also fails, by definition, where no kept row reaches window_end before the first closed:
        # the early closed, the 19-row cases (their rows stop at start_ref + 18) and a None start_ref.
        cases = [(self.ga(phases=early), {'keptReader', 'keptAtWindowEnd', 'closedAfter'}),  # an early closed is also the first closed
                 (self.ga(phases=self.committed('assigned') + [closed]), {'keptReader'}),  # never committed
                 (self.ga(phases=rows(19) + [closed]), {'keptReader', 'keptAtWindowEnd'}),  # fewer than need
                 (self.ga(phases=rows(19) + [late, closed]), {'keptReader'}),  # fewer than need, alone
                 (self.ga(phases=rows(19) + [{'t': self.START, 'error': 'OperationalError'}] * 40 + [closed]),
                  {'keptReader', 'keptAtWindowEnd'}),  # errors do not count
                 (self.ga(phases=[{'t': self.START, 'phase': None}] + self.committed() + [closed]), {'keptReader'}),  # no DB row yet: fail closed
                 (self.ga(states=exits), {'keptRun'}),  # exited at start_ref + 5
                 (self.ga(phases=self.committed() + [{'t': self.START + 50.25, 'phase': 'closed'}]), {'closedAfter'}),  # after start_ref + 20 + 30
                 (self.ga(deny=self.START + 1), {'noDenyMarker'}),
                 (self.ga(final={'state': 'exited', 'exit': {'code': 7}}), {'exitedZero'}),
                 (self.ga(emptied=None), {'receipt'}),
                 (self.ga(start_ref=None), {'keptRun', 'keptReader', 'keptAtWindowEnd', 'closedAfter'})]  # every timed check
        for verdict, expected in cases:
            self.assertEqual((verdict['pass'], self.failed(verdict)), (False, expected), verdict)
        self.assertTrue(self.ga(phases=rows(20) + [closed])['pass'])  # need rows exactly, the last at window_end
        self.assertTrue(self.ga(phases=self.committed() + [{'t': self.START + 50, 'phase': 'closed'}])['pass'])  # closed at the bound

    def test_ga_verdict_needs_a_kept_row_at_window_end(self):
        """Review r2 F1: a reader that closed while the orphan ran, with every read from the close to window_end errored or
        missing, must not pass (가); one error-free kept row at or after window_end, before the first closed, is enough."""
        states = [{'t': round(0.2 * i, 3), 'state': 'running'} for i in range(115)]  # running until 22.8
        early = [{'t': self.START + 0.25 * i, 'phase': 'committed'} for i in range(37)]  # 2.0 to 11.0
        errors = [{'t': 11.25 + 0.25 * i, 'error': 'OperationalError'} for i in range(40)]  # 11.25 to 21.0 (window_end)
        closed = [{'t': 21.25 + 0.25 * i, 'phase': 'closed'} for i in range(8)]  # from 21.25
        stray = closed[:1] + [{'t': 21.5, 'phase': 'committed'}] + closed[1:]  # a kept row after the first closed does not count
        for phases in (early + errors + closed, early + closed, early + errors + stray):  # the reviewer's two timelines, and the order rule
            verdict = self.ga(states=states, phases=phases)
            self.assertEqual((verdict['pass'], self.failed(verdict)), (False, {'keptAtWindowEnd'}), verdict)
        masked = w1_windows.phase_evidence(early + errors + closed)
        self.assertEqual((masked['lastKeptBeforeClose'], masked['phaseErrors'], masked['phaseErrorTimes']), (11.0, 40, [r['t'] for r in errors]))
        good = [{'t': self.START + 0.25 * i, 'phase': 'committed'} for i in range(75)]  # 2.0 to 20.5
        error = lambda t: {'t': t, 'error': 'OperationalError'}
        for around in ([error(20.75), error(21.0), {'t': 21.25, 'phase': 'committed'}, error(21.5), error(21.75)] + closed[3:],  # after window_end
                       [error(20.75), {'t': 21.0, 'phase': 'committed'}, error(21.25), error(21.5)] + closed[2:]):  # at window_end
            verdict = self.ga(states=states, phases=good + around)
            self.assertTrue(verdict['pass'], verdict)

    def test_na_verdict(self):
        phases, exited = [{'t': 1.0, 'phase': 'committed'}, {'t': 2.0, 'phase': 'closed'}], {'state': 'exited', 'exit': {'code': 0}}
        self.assertEqual(w1_windows.na_verdict(phases, 1.5, None, exited), {'receipt': True, 'closed': True, 'noDenyMarker': True, 'exitedZero': True,
                                                                           'pass': True})
        for verdict, expected in ((w1_windows.na_verdict(phases[:1], 1.5, None, exited), {'closed'}),
                                  (w1_windows.na_verdict(phases, 1.5, 0.5, exited), {'noDenyMarker'}),
                                  (w1_windows.na_verdict(phases, 1.5, None, {'state': 'exited', 'exit': {'code': 7}}), {'exitedZero'}),
                                  (w1_windows.na_verdict(phases, None, None, exited), {'receipt'})):
            self.assertEqual((verdict['pass'], self.failed(verdict)), (False, expected), verdict)

    def test_phase_watch_records_after_the_nonce_and_errors(self):
        clock, state, first = FakeClock(), {'nonce': None}, threading.Event()
        outcomes = iter(['committed', OSError('locked'), 'closed'])

        def nonce_of():
            value = state['nonce']  # read before the event, so the thread's first sample keeps its None
            first.set()
            return value

        def read(nonce):
            self.assertEqual(nonce, 'n1')
            value = next(outcomes)
            if isinstance(value, Exception):
                raise value
            return value
        watch = w1_windows.PhaseWatch(nonce_of, read, clock, interval=3600)
        self.assertTrue(first.wait(5))  # its thread sampled once with no nonce, then waits out the interval
        state['nonce'] = 'n1'
        for now in (1001.0, 1002.0, 1003.0):
            clock.now = now
            watch.sample()
        self.assertTrue(watch.saw('committed') and watch.saw('closed') and not watch.saw('revoked'))
        rows = watch.result()
        self.assertTrue(watch.stop.is_set())
        self.assertEqual(rows, [{'t': 1001.0, 'phase': 'committed'}, {'t': 1002.0, 'error': 'OSError'}, {'t': 1003.0, 'phase': 'closed'}])
        self.assertEqual(w1_windows.phase_evidence([{'t': 1, 'phase': None}] + rows), {
            'phaseSamples': 4, 'phaseErrors': 1, 'phaseTransitions': [{'t': 1, 'phase': None}, rows[0], rows[2]],
            'lastKeptBeforeClose': 1001.0, 'phaseErrorTimes': [1002.0]})
        many = w1_windows.phase_evidence([{'t': float(i), 'error': 'OperationalError'} for i in range(150)])
        self.assertEqual((many['phaseErrors'], many['phaseErrorTimes'], many['lastKeptBeforeClose']), (150, [float(i) for i in range(100)], None))
        # Its own thread: no row before the nonce, one error row, and the loop goes on to the closed phase.
        nonces, errors = iter([None]), iter([OSError('locked')])

        def read_live(nonce):
            for error in errors:
                raise error
            return 'closed'
        live = w1_windows.PhaseWatch(lambda: next(nonces, 'n1'), read_live, interval=0.01)
        deadline = time.monotonic() + 5
        while not live.saw('closed') and time.monotonic() < deadline:
            time.sleep(0.01)
        rows = live.result()
        self.assertEqual((rows[0].get('error'), sum('error' in r for r in rows), live.saw('closed')), ('OSError', 1, True))

    def test_seal_follows_the_instance_proof(self):
        """A stub Session (no source-order shortcut): the launch, the phase, the instance proof, then the seal or reseal."""
        with tempfile.TemporaryDirectory() as tmp:
            stderr = Path(tmp) / 'stderr.log'
            stderr.write_text('start-phase run=x phase=bridge elapsed_ms=6100\nfirst-data-painted run=x elapsed_ms=6500 visible=true\n')
            for reseal in (False, True):
                order = []
                stub = Fake(ownership=Path(tmp) / 'ownership.json', evidence=Path(tmp), launched=False, load=lambda: {},
                            windows=lambda path: 'C:\\owned\\ownership.json', observed=lambda name, operation, needs=(): operation(),
                            native=lambda script, timeout=200, **params: order.append('launch') or {'stderr': 'C:\\owned\\stderr.log'},
                            set_phase=lambda side: order.append('phase'), instance=lambda side: order.append('instance') or {'status': 'PASS'})
                stub.seal_after_launch = lambda reseal, stub=stub: driver.Session.seal_after_launch(stub, reseal)
                with patch.object(driver_windows, 'command', lambda argv, **kwargs: Fake(stdout=str(stderr) + '\n')), \
                        patch.object(driver.wsl_owned, 'seal', lambda *args: order.append('seal') or {}), \
                        patch.object(driver.wsl_owned, 'reseal', lambda *args: order.append('reseal') or {}):
                    proof, sc2 = driver.Session.launch_and_prove(stub, 'candidate', reseal=reseal)
                self.assertEqual(order, ['launch', 'phase', 'instance', 'reseal' if reseal else 'seal'])
                self.assertEqual((proof, len(sc2['firstDataPainted']), stub.launched), ({'status': 'PASS'}, 1, True))
                self.assertEqual(json.loads((Path(tmp) / 'sc2-candidate.json').read_text())['startPhases'],
                                 [{'run': 'x', 'phase': 'bridge', 'elapsed_ms': 6100}])

    def ab_g(self, extra_a=(), extra_b=()):
        """W1.ab_g on a scripted product. The shared control dir already holds another run's files (zzzz), deny marker included."""
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, str(tmp))
        control, db = tmp / 'control', tmp / 'devbox.db'
        control.mkdir()
        writer = make_attempts(db, [('zzzz', 'closed')], wal=True)
        self.addCleanup(writer.close)
        for kind in self.FILES:
            (control / ('zzzz.' + kind)).write_text(json.dumps({'pid': 9, 'creationTime': '9', 'runId': 'r0'}))
        # run id: (nonce, seconds it stays live, (seconds after its first runtime.get, a control file or a DB phase)...)
        script = {'r1': ('aaaa', 22.5, ((1.5, 'holder-ready'), (2.0, 'assigned.json'), (2.0, 'assigned'), (2.5, 'committed'), (22.7, 'emptied.json'),
                                        (23.0, 'closed')) + tuple(extra_a)),
                  'r2': ('bbbb', 1.2, ((0.4, 'holder-ready'), (0.4, 'assigned.json'), (0.4, 'committed'), (1.6, 'emptied.json'), (1.9, 'closed'))
                         + tuple(extra_b))}
        clock, seen, calls, records = DrivenClock(), {}, [], []

        def play(run_id, what):
            nonce = script[run_id][0]
            if what in self.FILES:
                (control / (nonce + '.' + what)).write_text(json.dumps({'pid': 1, 'creationTime': '2', 'runId': run_id}))
            else:
                set_phases(writer, [(nonce, what)])

        def rpc(method, params):
            calls.append(method)
            if method == 'runtime.runs':
                return {'items': [{'id': 'r1', 'defId': 's7w1a'}, {'id': 'r2', 'defId': 's7w1b'}]}
            if method != 'runtime.get':
                return {}
            run_id = params['runId']
            if run_id not in seen:
                seen[run_id] = clock.now
                clock.events += [(clock.now + at, lambda what=what: play(run_id, what)) for at, what in script[run_id][2]]
            t = clock.now - seen[run_id]
            state = 'starting' if t < 0.5 and run_id == 'r1' else 'running' if t < script[run_id][1] else 'exited'
            return {'run': {'id': run_id, 'state': state, 'exit': {'code': 0} if state == 'exited' else None}}
        w1 = w1_windows.W1(rpc, lambda: {'windowsRoot': 'C:\\dev\\devbox-s7-accept-test'}, lambda *args, **kwargs: records.append(args[:2] + args[3:4]),
                           tmp, None, answers(), 'm' * 20, None, clock=clock)
        w1.project_id = 'pw'
        with patch.object(w1_windows, 'accept_db', lambda m: calls.append('accept_db') or db), \
                patch.object(w1_windows, 'control_dir', lambda run, root: control), \
                patch.object(w1_windows, 'ControlWatch', type('DrivenControl', (Driven, w1_windows.ControlWatch), {})), \
                patch.object(w1_windows, 'PhaseWatch', type('DrivenPhases', (Driven, w1_windows.PhaseWatch), {})):
            w1.ab_g({'W1-AB', 'W1-G'})
        self.assertEqual(calls[0], 'accept_db')  # proved owned before any run starts
        cases = {name: json.loads((tmp / 'cases' / (name + '.json')).read_text()) for name in ('W1-AB', 'W1-G')}
        return {case: (status, reason) for case, status, reason in records}, cases['W1-AB'], cases['W1-G']

    def test_ab_g_judges_only_its_own_nonce(self):
        records, row, g = self.ab_g()
        self.assertEqual(records, {'W1-AB': ('PASS', None), 'W1-G': ('PASS', None)})
        self.assertEqual((row['ga']['nonce'], row['na']['nonce'], row['parts']), ('aaaa', 'bbbb', {'ga': True, 'na': True}))
        self.assertEqual(row['ga']['whileRunning'][0], {'t': 1000.0, 'state': 'starting'})  # the pre-start sample is live
        self.assertEqual([r['phase'] for r in row['ga']['phaseTransitions']], ['assigned', 'committed', 'closed'])
        self.assertEqual((row['ga']['phaseErrors'], row['ga']['phaseSamples'] >= 20, row['ga']['verdict']['pass']), (0, True, True))
        self.assertTrue({'runId', 'whileRunning', 'final', 'states', 'control', 'nonce', 'verdict', 'phaseSamples', 'phaseErrors',
                         'phaseTransitions', 'lastKeptBeforeClose', 'phaseErrorTimes'} <= set(row['ga']))
        self.assertTrue({'lastKeptBeforeClose', 'phaseErrorTimes'} <= set(row['na']))
        # window_end = holder-ready (1001.5) + 19; the last kept row before the close is after it, and no read errored
        self.assertEqual((row['ga']['lastKeptBeforeClose'] >= 1020.5, row['ga']['phaseErrorTimes'], row['ga']['verdict']['keptAtWindowEnd']),
                         (True, [], True))
        self.assertEqual(g['assignedAfterSendSeconds'], 2.0)  # this nonce's assigned.json, not zzzz's (first seen at 0.5 s)
        records, row, _ = self.ab_g(extra_a=[(10.0, 'closed')], extra_b=[(1.0, 'closed.json')])
        self.assertEqual(records['W1-AB'], ('FAIL', 'Failed parts: ga (keptReader,keptAtWindowEnd,closedAfter),na (noDenyMarker)'))
        self.assertEqual(row['parts'], {'ga': False, 'na': False})

    def test_changed_helpers_pass_the_validate_scans(self):
        """validate.py (run at the start of the Windows flow) scans the helpers' raw text; the two changed helpers stay clean."""
        sources = {name: text for name, text in validate.helpers().items() if name in ('w1_windows.py', 'driver.py')}
        self.assertEqual(sorted(sources), ['driver.py', 'w1_windows.py'])
        self.assertEqual(validate.scan_forbidden(sources) + validate.scan_gh(sources) + validate.scan_tool_paths(sources), [])


class FixS85Round2(unittest.TestCase):
    """Ruling 153. D7: claude's trust screen redraws after Down; D8: a codex slash command needs a settle before Enter and its screen
    predicates ignore the composer line; D9: SN2's reason follows the answer."""

    class Pane:
        """A fake pane: `shots` is a function of (number of captures so far, events so far) -> lines."""

        def __init__(self, clock, shots):
            self.clock, self.shots, self.events, self.captures = clock, shots, [], 0

        def capture(self, tid, tool=None):
            self.captures += 1
            lines = self.shots(self.captures, self.events)
            self.events.append(('capture', self.clock.now, list(lines)))
            return lines

        def key(self, tid, key, rule=None, project=None):
            self.events.append(('key', self.clock.now, key, rule))

        def type_text(self, tid, text, cl3_folder=None):
            self.events.append(('type', self.clock.now, text))

    def live(self, shots, **values):
        clock = FakeClock()
        pane = self.Pane(clock, shots)
        live = object.__new__(agents_live.Live)
        live.pane, live.clock, live.data, live.answers = pane, clock, {}, answers(**values)
        return live, pane

    NO = ['Do you trust the files in this folder?', '❯ No, exit', '  Yes, I trust this folder']
    YES = ['Do you trust the files in this folder?', '  No, exit', '❯ Yes, I trust this folder']

    def test_claude_trust_waits_for_the_redraw(self):
        def shots(n, events):
            downs = sum(1 for e in events if e[0] == 'key' and e[2] == 'Down')
            return self.YES if downs and n >= 4 else self.NO
        live, pane = self.live(shots)
        agents_live.accept_trust(live, 'H1', 'claude', 't2', 'P-TOOLS')
        keys = [e for e in pane.events if e[0] == 'key']
        self.assertEqual([(k[2], k[3]) for k in keys], [('Down', None), ('Enter', 'trust-claude')])
        enter = pane.events.index(keys[1])
        self.assertEqual(pane.events[enter - 1][0], 'capture')
        self.assertIn('❯ Yes, I trust this folder', pane.events[enter - 1][2])

    def test_claude_trust_refuses_without_the_selection(self):
        live, pane = self.live(lambda n, events: self.NO)
        with self.assertRaisesRegex(agents_live.Refused, 'not selected within 3 s'):
            agents_live.accept_trust(live, 'H1', 'claude', 't2', 'P-TOOLS')
        keys = [e[2] for e in pane.events if e[0] == 'key']
        self.assertEqual(keys, ['Down'])
        self.assertGreaterEqual(live.clock.now - 1000.0, agents_live.TIMEOUTS['trustSelect'])

    def test_command_waits_before_enter(self):
        live, pane = self.live(lambda n, events: ['❯ /quit'] if any(e[0] == 'type' for e in pane.events) and not any(e[0] == 'key' for e in pane.events) else ['idle'])
        self.assertTrue(live.command('H1', 't2', '/quit', 'claude'))
        kinds = [e[0] for e in pane.events]
        typed, enter = kinds.index('type'), kinds.index('key')
        between = pane.events[typed + 1:enter]
        self.assertEqual(pane.events[enter][3], 'command')
        self.assertEqual(between[0][0], 'capture')
        self.assertIn('❯ /quit', between[0][2])
        self.assertEqual(between[-1][0], 'capture')
        self.assertGreaterEqual(pane.events[enter][1] - between[0][1], agents_live.COMMAND_SETTLE)
        self.assertGreaterEqual(pane.events[enter][1] - between[-1][1], 0)
        self.assertGreater(between[-1][1], between[0][1])

    def test_command_without_echo_presses_no_enter(self):
        live, pane = self.live(lambda n, events: ['idle'])
        self.assertFalse(live.command('H1', 't2', '/quit', 'codex'))
        self.assertEqual([e[0] for e in pane.events if e[0] in ('key',)], [])
        self.assertEqual(live.data['H1']['noEcho'], ['/quit'])
        self.assertNotIn('leftover', live.data['H1'])

    def test_command_clears_a_codex_leftover(self):
        typed = lambda events: any(e[0] == 'type' for e in events)
        stuck, pane = self.live(lambda n, events: ['› /quit'] if typed(events) else ['› '])
        self.assertFalse(stuck.command('H1', 't2', '/quit', 'codex'))
        self.assertEqual([e[2] for e in pane.events if e[0] == 'key'], ['Enter', 'C-u'])
        self.assertEqual(stuck.data['H1']['leftover'], ['/quit'])
        clear, pane = self.live(lambda n, events: ['› /quit'] if typed(events) and not any(e[0] == 'key' for e in events) else ['› '])
        self.assertTrue(clear.command('H1', 't2', '/quit', 'codex'))
        self.assertEqual([e[2] for e in pane.events if e[0] == 'key'], ['Enter'])
        self.assertNotIn('leftover', clear.data['H1'])

    def test_screen_text_ignores_the_codex_composer(self):
        rename = dict((name, pattern) for name, _, pattern in agents_live.CODEX_SCREENS)['rename']
        self.assertEqual(agents_live.screen_text(['› /feedback', '  hint']), '  hint')
        self.assertIsNone(re.search(r'(?i)feedback', agents_live.screen_text(['› /feedback'])))
        self.assertIsNone(rename.search(agents_live.screen_text(['› /rename'])))
        self.assertTrue(re.search(r'(?i)feedback|Tell us more', agents_live.screen_text(['Tell us more about it'])))
        self.assertIsNone(re.search(r'(?i)goal', agents_live.screen_text(['› /goal Reply with OK'][-12:])))

    def test_sn2_reason_follows_the_answer(self):
        def finish(**values):
            live, _ = self.live(lambda n, events: [], **values)
            done = []
            live.finish = lambda case, status, reason=None, partial=None, **k: done.append((status, reason))
            live.sn2 = {'opencode': [{'result': 'accepted'}], 'pi': [{'result': 'accepted'}]}
            agents_live.record_sn2(live)
            return done[0][1]
        true = finish(Q1=True, Q2=True)
        self.assertNotIn(agents_live.live_reason('R-Q1'), true)
        self.assertIn('claude part not recorded: the claude block ended before SN2', true)
        self.assertIn('codex part not recorded: the codex block ended before SN2', true)
        false = finish(Q1=False, Q2=False)
        self.assertIn(agents_live.live_reason('R-Q1'), false)
        self.assertIn(agents_live.live_reason('R-Q2'), false)


class FixS85Round3(unittest.TestCase):
    """Ruling 154, D10: claude's login-expiry warning, exactly that line, is a passive notice; other login text still stops."""

    def test_claude_login_expiry_warning_is_a_notice(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        m = {'nonce': NONCE, 'terminalIds': ['t1'], 'agents': {}}
        pane, _ = screen_pane(RUN_8AD0_CLAUDE, m)
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None,
                                clock=FakeClock(), home=tmp.name)
        self.assertIn(LOGIN_WARNING, RUN_8AD0_CLAUDE)
        self.assertTrue(any(line.startswith('❯') for line in RUN_8AD0_CLAUDE))
        pane.begin('H1')
        live.capture('H1', 't1', 'claude')
        live.capture('H1', 't1', 'claude')
        self.assertIsNone(pane.stopped)
        live.finish('H1', 'PASS')
        row = json.loads((Path(tmp.name) / 'cases' / 'H1.json').read_text())
        self.assertEqual(row['passiveNotices'], [{'lines': agents_live.redact([LOGIN_WARNING]), 'seen': 2}])

    def test_other_login_text_still_stops(self):
        def swap(new):
            return [new if line == LOGIN_WARNING else line for line in RUN_8AD0_CLAUDE]
        cases = [(RUN_8AD0_CLAUDE + ['  Please run /login'], 'claude'),
                 (swap('⚠ Your login expires today · run /login to renew'), 'claude'),
                 (swap('⚠ Your login expires in 3 hours · run /login to renew'), 'claude'),
                 (swap(LOGIN_WARNING + ' now'), 'claude'),
                 (swap(LOGIN_WARNING[2:]), 'claude'),
                 (swap('Your login has expired · run /login to sign in again'), 'claude'),
                 (RUN_8AD0_CLAUDE, 'codex'), (RUN_8AD0_CLAUDE, 'opencode'), (RUN_8AD0_CLAUDE, 'pi')]
        for lines, tool in cases:
            pane, _ = screen_pane(lines)
            with self.assertRaises(agents_live.StopPrompt, msg=(tool, lines)) as caught:
                pane.capture('t1', tool)
            self.assertEqual(caught.exception.pattern, 'login', (tool, lines))

    def test_both_notices_are_named_in_the_readme(self):
        text = harness_readme()
        self.assertIn('⚠ Your login expires in <N> days · run /login to renew', text)
        self.assertIn('New version <x.y.z> is available. Run pi update', text)
