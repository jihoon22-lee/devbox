import driver_support
from pathlib import Path
from unittest.mock import patch
import common
import daemon_rows
import driver
import evidence
import inspect
import json
import shutil
import tempfile
import unittest
import w1_windows
from test_s7_support import Fake, FakeClock, NO_LOCK, RpcError, answers, wsl_owned


class FixC1(unittest.TestCase):
    """Item 4: the product omits an empty startupProblems (crates/protocol/src/system.rs:29-31)."""

    def rows(self, info_fails_after_restore=False, win=None, before_setup=None):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        config = root / 'config.toml'
        text = '[pc]\nname = "s7-accept-fixture"\n'
        config.write_text(text)
        m = {'configPath': str(config), 'configText': text, 'fixtureRoot': str(root)}
        state = {'problems': None, 'restored': False}

        def setup(trigger):
            if before_setup:
                before_setup(trigger)
            if trigger == 'redeploy':  # only the restart reloads the config
                broken = config.read_text() != text
                state['problems'] = [{'kind': 'config', 'path': str(config)}] if broken else None
                state['restored'] = not broken
            return {'trigger': trigger, 'status': 'PASS'}

        def rpc(method, params):
            self.assertEqual(method, 'system.info')
            if info_fails_after_restore and state['restored']:
                raise RpcError('internal')
            return {'instance': 'accept', **({'startupProblems': state['problems']} if state['problems'] else {})}
        rows = daemon_rows.DaemonRows(rpc, lambda: m, lambda *a, **k: None, root, 'wsl-fresh', daemon=Fake(setup=setup), clock=FakeClock(), win=win)
        ids = {'MainPID': '7', 'InvocationID': 'i', 'ActiveState': 'active'}
        with patch.object(daemon_rows, 'require_lock', NO_LOCK), patch.object(daemon_rows, 'unit_ids', lambda: ids):
            rows.c1()
        return json.loads((root / 'cases' / 'C1.json').read_text()), str(config)

    def test_absent_field_reads_as_empty(self):
        row, config = self.rows()
        self.assertEqual(row['parts'], {'a': True, 'b': True, 'c': True})
        self.assertEqual(row['launchOnlyStartupProblems'], [])
        self.assertEqual([s['startupProblems'] for s in row['steps']], [[], [{'kind': 'config', 'path': config}], []])
        self.assertEqual(row['status'], 'NOT_RUN')  # WSL-only: the Windows half (R-IOP½)

    def test_no_answer_is_not_an_empty_list(self):
        row, _ = self.rows(info_fails_after_restore=True)
        self.assertIs(row['parts']['c'], False)
        self.assertIsNone(row['steps'][-1]['startupProblems'])
        self.assertTrue(row['steps'][-1]['infoError'])

    def test_setup_waits_for_the_native_relaunch_to_finish_its_own_setup(self):
        calls = []

        def sc2(record, clock):
            self.assertEqual(record['pid'], 4243)
            calls.append('first-data')
            return {'firstDataPainted': [{'run': '4243'}]}

        win = Fake(stop_owned=lambda: {}, launch=lambda: {'pid': 4243}, sc2=sc2)
        row, _ = self.rows(win=win, before_setup=calls.append)
        self.assertEqual(calls, ['first-data', 'launch', 'redeploy', 'redeploy'])
        self.assertEqual(row['status'], 'PASS')

    def test_the_relaunch_keeps_its_first_data_and_start_phases(self):
        """1.0.1: before the CLI setup steps, C1 reads the relaunch's own stderr log through the real parser and keeps the
        first-data-painted and start-phase lines in `relaunch`. Recorded only: a log it cannot read is kept as the error."""
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, str(tmp))
        log = tmp / 'native-relaunch.stderr.log'
        log.write_text('start-phase run=4243 phase=supervise elapsed_ms=80\nstart-phase run=4243 phase=install-kept elapsed_ms=1830\n'
                       'start-phase run=4243 phase=bridge elapsed_ms=2950\nfirst-data-painted run=4243 elapsed_ms=3400 visible=true\n'
                       'start-phase run=4243 phase=bridge elapsed_ms=9100\n')  # a reconnect recorded in the same log
        calls = []

        def native(script, timeout=200, **params):
            calls.append((script, params['Action']))
            return {'pid': 4243, 'stderr': 'C:\\owned\\native-relaunch.stderr.log'} if params['Action'] == 'launch' else {'stopped': True}
        win = driver.NativeOps(Fake(launched=False, ownership=tmp / 'ownership.json', windows=lambda path: 'C:\\owned\\' + Path(path).name, native=native))
        wslpath = lambda argv, **kwargs: Fake(stdout=str(log) + '\n') if argv[:2] == ['wslpath', '-u'] else self.fail(argv)
        with patch.object(driver_support, 'command', wslpath):
            row, _ = self.rows(win=win)
        self.assertEqual(calls, [('native-lifecycle.ps1', 'stop-owned'), ('native-lifecycle.ps1', 'launch')])
        self.assertEqual((row['status'], row['steps'][0]['step'], row['steps'][0]['result']['launch']['pid']), ('PASS', 'app-relaunch', 4243))
        self.assertEqual(row['relaunch']['firstDataPainted'], [{'run': '4243', 'elapsed_ms': 3400, 'visible': 'true'}])
        self.assertEqual([(p['run'], p['phase'], p['elapsed_ms']) for p in row['relaunch']['startPhases']],
                         [('4243', 'supervise', 80), ('4243', 'install-kept', 1830), ('4243', 'bridge', 2950), ('4243', 'bridge', 9100)])
        self.assertEqual((row['relaunch']['startPhasesIgnored'], row['relaunch']['waitedSeconds']), (0, 0.0))

        def unreadable(argv, **kwargs):
            raise common.CommandFailed(argv, 1, 'wslpath: no such path')
        with patch.object(driver_support, 'command', unreadable):
            row, _ = self.rows(win=win)
        self.assertEqual((row['status'], sorted(row['relaunch'])), ('PASS', ['error']))


class StartPhases(unittest.TestCase):
    """1.0.1: the app's `start-phase run=<id> phase=<name> elapsed_ms=<n>` lines (app/src-tauri/src/core/paint_trace.rs,
    start_phase_line) next to first-data-painted, in A2's record."""

    def test_parse_keeps_each_start_phase_in_log_order_and_ignores_another_form(self):
        text = ('start-phase run=4242 phase=supervise elapsed_ms=120\n'
                'start-phase run=4242 phase=install-kept elapsed_ms=1830\r\n'
                'start-phase run=4242 phase=install-sent elapsed_ms=\n'  # no number
                'start-phase run=4242 phase=setup elapsed_ms=2400 extra\n'  # another field
                'start-phase run=4242 elapsed_ms=2500\n'  # no phase
                ' start-phase run=4242 phase=doctor elapsed_ms=2700\n'  # not a line of its own
                'first-data-painted run=4242 elapsed_ms=6500 visible=true\n'
                'start-phase run=4242 phase=bridge elapsed_ms=9100\n')
        sc2 = evidence.parse_sc2(text)
        self.assertEqual(sc2['startPhases'], [{'run': '4242', 'phase': 'supervise', 'elapsed_ms': 120},
                                              {'run': '4242', 'phase': 'install-kept', 'elapsed_ms': 1830},
                                              {'run': '4242', 'phase': 'bridge', 'elapsed_ms': 9100}])
        self.assertEqual(sc2['startPhasesIgnored'], 3)
        # first-data-painted is read as before, with the same run form, and a start-phase line is never one.
        self.assertEqual(sc2['firstDataPainted'], [{'run': '4242', 'elapsed_ms': 6500, 'visible': 'true'}])
        self.assertEqual(evidence.parse_sc2('start-phase run=1 phase=bridge elapsed_ms=5\n')['firstDataPainted'], [])
        # Every name the product logs, in its run order.
        names = ('supervise', 'distro', 'systemd', 'user-manager', 'bundle-read', 'bundle-hash', 'install-kept', 'install-sent', 'setup',
                 'doctor', 'bridge')
        lines = ''.join('start-phase run=4242 phase=%s elapsed_ms=%d\n' % (name, 100 * k) for k, name in enumerate(names))
        self.assertEqual([p['phase'] for p in evidence.parse_sc2(lines)['startPhases']], list(names))
        self.assertIn("measurement={'firstDataPainted': first, 'startPhases': sc2['startPhases'],", inspect.getsource(driver.Session.fresh_flow))

    def test_the_wait_ends_at_first_data_or_at_its_bound(self):
        with tempfile.TemporaryDirectory() as tmp:
            log, clock = Path(tmp) / 'stderr.log', FakeClock()
            sc2 = evidence.wait_sc2(log, clock=clock)  # no log at all: the bound ends the wait, and the row shows it
            self.assertEqual((sc2['firstDataPainted'], sc2['startPhases'], sc2['waitedSeconds']), ([], [], 60.0))
            log.write_text('start-phase run=7 phase=distro elapsed_ms=300\nfirst-data-painted run=7 elapsed_ms=2100 visible=false\n')
            sc2 = evidence.wait_sc2(log, clock=clock)
            self.assertEqual((len(sc2['firstDataPainted']), len(sc2['startPhases']), sc2['waitedSeconds']), (1, 1, 0.0))


class FixTrustContext(unittest.TestCase):
    """Item 5: the app's projects.trust_preview params per operation, and the app's ensure() rule."""

    def test_params_per_operation(self):
        ctx = common.trust_context
        self.assertEqual(ctx('p', 'create', worktree=True), {'id': 'p', 'operation': 'create', 'agentId': None, 'worktrees': [], 'worktree': True})
        for op in ('run', 'launch'):
            self.assertEqual(ctx('p', op), {'id': 'p', 'operation': op, 'agentId': None, 'worktrees': [], 'worktree': None})
        for op in ('test', 'discard', 'merge', 'pr'):
            self.assertEqual(ctx('p', op, agent_id='a1'), {'id': 'p', 'operation': op, 'agentId': 'a1', 'worktrees': [], 'worktree': None})
        self.assertEqual(ctx('p', 'cleanup', worktrees=['/w/1']), {'id': 'p', 'operation': 'cleanup', 'agentId': None, 'worktrees': ['/w/1'],
                                                                   'worktree': None})
        for bad in (dict(operation='create'), dict(operation='create', worktree='yes'), dict(operation='run', agent_id='a1'),
                    dict(operation='launch', worktree=True), dict(operation='discard'), dict(operation='merge', agent_id='a1', worktrees=['/w']),
                    dict(operation='cleanup'), dict(operation='cleanup', worktrees=['/w'], agent_id='a1'), dict(operation='everything')):
            with self.assertRaises(ValueError, msg=repr(bad)):
                ctx('p', **bad)

    def test_ensure_mirrors_the_app(self):
        def daemon(reply):
            calls = []

            def rpc(method, params):
                calls.append((method, params))
                return dict(reply) if method == 'projects.trust_preview' else {}
            return calls, rpc
        context = common.trust_context('p', 'run')
        base = {'projectId': 'p', 'canonicalPath': '/f/p', 'scopeVersion': 1}
        for reply in ({'requiresApproval': False, 'approved': False}, {'requiresApproval': True, 'approved': True, 'digest': 'd', 'config': {}}):
            calls, rpc = daemon(dict(base, **reply))
            row = common.ensure_trust(rpc, context)
            self.assertEqual(calls, [('projects.trust_preview', context)])
            self.assertFalse(row['approvedNow'])
        calls, rpc = daemon({'projectId': 'p', 'canonicalPath': '/f/p', 'digest': 'd9', 'scopeVersion': 4, 'approved': False, 'requiresApproval': True,
                             'config': {'agent': {}}})
        row = common.ensure_trust(rpc, context)
        self.assertEqual(calls[1], ('projects.trust_approve', {'id': 'p', 'expectedCanonicalPath': '/f/p', 'expectedDigest': 'd9',
                                                               'expectedScopeVersion': 4}))
        self.assertTrue(row['approvedNow'])
        for reply in ({'digest': None, 'config': {}}, {'digest': 'd', 'config': None}, {'projectId': 'other', 'digest': 'd', 'config': {}}):
            calls, rpc = daemon(dict(base, approved=False, requiresApproval=True, **reply))
            with self.assertRaises(RuntimeError, msg=repr(reply)):
                common.ensure_trust(rpc, context)
            self.assertEqual([m for m, _ in calls], ['projects.trust_preview'])  # refused: no approval, and the caller makes no call


class FixWindowsRunTrust(unittest.TestCase):
    """Item 5 on the Windows rows: W1 and A4 preview a run with the app's run context; the owned RPC refuses the old shape."""

    def test_w1_previews_and_approves_as_the_app(self):
        calls = []

        def rpc(method, params):
            calls.append((method, params))
            if method == 'projects.trust_preview':
                return {'projectId': 'pw', 'canonicalPath': '/f/pw', 'scopeVersion': 2, 'digest': 'd2', 'config': {}, 'requiresApproval': True,
                        'approved': False, 'runDefinitions': [{'id': 's7w1a'}, {'id': 's7w1e'}]}
            return {}
        w1 = w1_windows.W1(rpc, None, None, tempfile.mkdtemp(), None, answers(), 'm' * 20, None)
        self.addCleanup(shutil.rmtree, str(w1.evidence))
        w1.project_id = 'pw'
        row = w1.approve()
        self.assertEqual(calls, [('projects.trust_preview', common.trust_context('pw', 'run')),
                                 ('projects.trust_approve', {'id': 'pw', 'expectedCanonicalPath': '/f/pw', 'expectedDigest': 'd2', 'expectedScopeVersion': 2})])
        self.assertEqual((row['runDefinitions'], row['approvedNow']), (['s7w1a', 's7w1e'], True))
        calls.clear()
        w1.rpc = lambda method, params: calls.append(method) or {'projectId': 'pw', 'requiresApproval': True, 'approved': False, 'digest': None}
        with self.assertRaises(RuntimeError):
            w1.approve()  # the app refuses an approval it cannot show; nothing is approved
        self.assertEqual(calls, ['projects.trust_preview'])

    def test_owned_rpc_takes_only_the_app_run_context(self):
        m = {'projectIds': ['pw'], 'agentIds': [], 'runIds': []}
        wsl_owned.authorize(m, 'projects.trust_preview', common.trust_context('pw', 'run'))
        with self.assertRaises(ValueError):
            wsl_owned.authorize(m, 'projects.trust_preview', {'id': 'pw', 'operation': 'run'})  # what W1 and A4 sent before
