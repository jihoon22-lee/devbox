from pathlib import Path
from unittest.mock import patch
import common
import daemon_rows
import driver
import evidence
import foreign_files
import hashlib
import json
import tempfile
import unittest
import update_fixture
import update_flow
import validate
import w1_windows
from test_s7_support import B_SHA, C_SHA, Fake, FakeClock, NONCE, NO_LOCK, answers, matrix
from test_s7_update_fakes import UpdateApp


class V101Flow(unittest.TestCase):
    """D5: the new flow and cases in the accounting, the teardown order, and the run on a scripted session."""

    def test_cases_are_listed(self):
        self.assertEqual(evidence.FLOWS['update'], ['UP1', 'UP2', 'A7', 'M4'])
        self.assertIn('A7', evidence.FLOWS['fresh'])
        self.assertLess(evidence.FLOWS['fresh'].index('A6'), evidence.FLOWS['fresh'].index('A7'))
        self.assertEqual((evidence.NEEDS['update'], evidence.NEEDS['fresh']['A7']), ({'UP2': {'UP1'}}, {'A1'}))
        self.assertTrue({'UP1', 'UP2', 'A7'} <= evidence.REQUIRES_NATIVE)
        self.assertIn('update', evidence.WINDOWS_FLOWS)
        self.assertIn('update', evidence.UPGRADE_FLOWS)
        for case in ('UP1', 'UP2', 'A7'):
            self.assertRegex(evidence.CASE_ROWS[case], '^1\\.0\\.1 \ubb36\uc74c ')
        for key in ('UP1.keepalive', 'UP2.noupdate', 'A7.noplant'):
            self.assertRegex(evidence.ROW_TEXT[key], '[\uac00-\ud7a3]')
        self.assertEqual(driver.selected_cases('update'), ['UP1', 'UP2', 'A7', 'M4'])
        self.assertEqual(driver.selected_cases('update', 'A7,M4'), ['A7', 'M4'])
        with self.assertRaisesRegex(ValueError, 'UP2 requires UP1'):
            driver.selected_cases('update', 'UP2')
        self.assertEqual(evidence.gates_for('update', 'UP1'), ['installer', 'native_identity', 'fixture'])
        self.assertEqual((evidence.gates_for('update', 'A7'), evidence.gates_for('fresh', 'A7')), (['installer'], ['installer']))
        m = matrix('update', Q0=True)
        m['gates'].update(installer={'status': 'PASS'}, native_identity={'status': 'PASS'}, fixture={'status': 'PASS'})
        with self.assertRaises(ValueError):
            evidence.record(m, 'UP1', 'PASS', ['x.json'], surface='wsl-artifact')
        evidence.record(m, 'UP1', 'PASS', ['x.json'], surface='installed-native')
        self.assertEqual(m['cases']['UP1']['status'], 'PASS')
        self.assertIn('update_flow', validate.NATIVE_MODULES)

    def test_teardown_adopts_before_the_exact_stop_and_plants_before_the_uninstall(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            install = root / 'install'
            install.mkdir()
            token = 'owned-0123456789ab'
            (install / foreign_files.MARKER).write_text(json.dumps({'token': token, 'sourceSha': C_SHA}))
            m = {'token': token, 'sourceSha': C_SHA, 'nativePreflight': {'installPath': 'C:\\i', 'appLocalData': 'C:\\l', 'appRoamingData': 'C:\\r', 'windowsRoot': 'C:\\w'}}
            calls = []

            def native(script, timeout=200, **params):
                calls.append((script, params.get('Action'), {k: v for k, v in params.items() if k not in ('Action', 'Ownership')}, timeout))
                if params.get('Action') == 'uninstall':
                    planted = json.loads((root / 'foreign-uninstall-planted.json').read_text())
                    self.assertEqual(foreign_files.compare(planted, foreign_files.observe(install, planted))['status'], 'PASS')  # planted before the action
                return {'ok': True}
            stub = Fake(ownership=root / 'ownership.json', evidence=root, cases=['A7', 'M4'], update_begun=True, a7=None, stage_dir=None,
                        windows=lambda path: 'C:\\e\\' + Path(path).name, native=native)
            operations = {}
            with patch.object(w1_windows, 'drvfs', lambda path: install):
                resources = driver.Session.native_teardown(stub, operations, m)
                self.assertEqual(operations['quit']()['status'], 'PASS')
                self.assertEqual([(c[1], c[2]) for c in calls], [('update-adopt', {'WaitSeconds': 600}), ('stop-owned', {}), ('update-observe', {})])
                self.assertGreater(calls[0][3], 600)  # the helper's own wait fits inside the call's timeout
                self.assertTrue((root / 'teardown-update-adopt.json').is_file())
                del calls[:]
                operations['windows_cleanup']()
            self.assertEqual(calls[0][1:3], ('uninstall', {'Foreign': 'C:\\e\\foreign-uninstall-planted.json'}))
            self.assertEqual(stub.a7['planted'], foreign_files.manifest(token, 'uninstall'))
            self.assertEqual(resources, ['C:\\i', 'C:\\l', 'C:\\r', 'C:\\w'])
            # Without an update begun and without A7: the plain stop and the plain uninstall, as before.
            del calls[:]
            plain = Fake(ownership=root / 'ownership.json', evidence=root, cases=['M4'], update_begun=False, a7=None, stage_dir=None,
                         windows=lambda path: 'C:\\e\\' + Path(path).name, native=native)
            operations = {}
            driver.Session.native_teardown(plain, operations, m)
            operations['quit']()
            operations['windows_cleanup']()
            self.assertEqual([(c[1], c[2]) for c in calls], [('stop-owned', {}), ('uninstall', {})])
            # A plant that fails is A7's own failure; the uninstall still runs, without the read.
            del calls[:]
            failing = Fake(ownership=root / 'ownership.json', evidence=root, cases=['A7'], update_begun=False, a7=None, stage_dir=None,
                           windows=lambda path: 'C:\\e\\' + Path(path).name, native=lambda script, timeout=200, **params: calls.append(params) or {})
            operations = {}
            with patch.object(w1_windows, 'drvfs', lambda path: root / 'absent'):
                driver.Session.native_teardown(failing, operations, m)
                operations['windows_cleanup']()
            self.assertIn('plantError', failing.a7)
            self.assertNotIn('Foreign', calls[0])

    def quit_script(self, observed, fail=()):
        calls = []

        def lifecycle(timeout=200, **params):
            action = params['Action']
            calls.append((action, params.get('WaitSeconds'), timeout))
            if action in fail:
                raise RuntimeError(action + ' failed')
            if action == 'update-observe':
                return observed.pop(0) if len(observed) > 1 else observed[0]
            return {'ok': action}
        return lifecycle, calls

    def test_quit_repeats_adopt_and_stop_until_nothing_owned_runs(self):
        clean = {'oldAlive': [], 'newApps': [], 'staged': []}
        lifecycle, calls = self.quit_script([clean])
        self.assertEqual(driver.quit_after_update(lifecycle, False), {'ok': 'stop-owned'})
        self.assertEqual([c[0] for c in calls], ['stop-owned'])  # no update began: the plain exact stop, as before
        # The runner relaunched the app after the first stop: a second round records and stops it.
        saved = []
        lifecycle, calls = self.quit_script([{'oldAlive': [], 'newApps': [{'pid': 7}], 'staged': []}, clean])
        result = driver.quit_after_update(lifecycle, True, saved.append)
        self.assertEqual([c[0] for c in calls], ['update-adopt', 'stop-owned', 'update-observe'] * 2)
        self.assertEqual(([c[1] for c in calls if c[0] == 'update-adopt'], result['status'], len(result['rounds'])), ([600, 120], 'PASS', 2))
        self.assertTrue(all(c[2] > c[1] for c in calls if c[0] == 'update-adopt'))
        self.assertEqual(len(saved[-1]), 2)
        # A runner that never ends: bounded, every round still tries the stop, and the result is an error (retained, FAIL).
        lifecycle, calls = self.quit_script([{'oldAlive': [], 'newApps': [], 'staged': [{'name': 'runner.exe'}]}])
        with self.assertRaisesRegex(RuntimeError, 'After 3 rounds .* an owned process may still run .left: .*runner.exe'):
            driver.quit_after_update(lifecycle, True)
        self.assertEqual([c[0] for c in calls], ['update-adopt', 'stop-owned', 'update-observe'] * 3)
        # A failing adopt never skips the stop, and is never a PASS even when nothing is seen running.
        lifecycle, calls = self.quit_script([clean], fail=('update-adopt',))
        with self.assertRaisesRegex(RuntimeError, 'update-adopt failed'):
            driver.quit_after_update(lifecycle, True)
        self.assertEqual([c[0] for c in calls].count('stop-owned'), 3)
        lifecycle, calls = self.quit_script([clean], fail=('update-observe',))
        with self.assertRaisesRegex(RuntimeError, 'update-observe failed'):
            driver.quit_after_update(lifecycle, True)

    def session(self, exe_changed=True, cases=('UP1', 'UP2', 'A7', 'M4'), app=None, adopted=({'pid': 7},), gap=True, answers_after=True, refuses_fixture=True,
                daemon_sha=C_SHA, daemon_before=(4242, 'inv-1'), daemon_after=(4242, 'inv-1')):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        token = 'owned-0123456789ab'
        run, stage, install, project = root / 'run', root / 'stage', root / 'install', root / 'P-U1'
        for folder in (run, run / 'cases', stage, install, project, project / 'tree'):
            folder.mkdir()
        (install / foreign_files.MARKER).write_text(json.dumps({'token': token, 'sourceSha': C_SHA}))
        (project / 'tree' / '.git').write_text('gitdir: x\n')
        installer = root / 'Devbox Accept_1.0.1_x64-setup.exe'
        installer.write_bytes(b'candidate accept installer')
        linux = 'a' * 64
        m = {'token': token, 'sourceSha': C_SHA, 'nonce': NONCE, 'nativePreflight': {'installPath': 'C:\\i'}, 'projectIdByName': {'P-U1': 'p1'},
             'projectPaths': {'P-U1': str(project)}, 'terminalIds': ['t9'], 'agents': {}}
        app, calls, observed = app or UpdateApp(version='1.0.1'), [], []
        rows = [{'oldAlive': [1], 'staged': [{'name': 'runner.exe'}], 'newApps': [], 'outcomes': []},
                {'oldAlive': [], 'staged': [{'name': 'runner.exe'}, {'name': 'installer.exe'}], 'newApps': [], 'outcomes': [{'outcome': 'running', 'error': ''}]},
                {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': []}]

        def native(script, timeout=200, **params):
            action = params.get('Action')
            calls.append((script, action, params.get('Command')))
            if script == 'native-cdp.ps1':
                integers = {k: v for k, v in params.items() if k in ('Generation', 'ConfirmationId')}
                return {'reply': app(params['Command'], **integers)}
            if action == 'update-begin':
                return {'startedUtc': 'x', 'cdpPort': params.get('Port')}
            if action == 'update-observe':
                row = rows.pop(0) if len(rows) > 1 else rows[0]
                observed.append(row)
                if not row['oldAlive']:
                    if refuses_fixture:
                        app.snapshot.update(phase='idle', enabled=False, disabledReason='channel')  # the relaunched app: another source SHA, no fixture
                    else:
                        app.snapshot.update(phase='idle')  # an app that still takes the baseline's fixture: the baseline build
                    app.exited = not answers_after
                return row
            if action == 'update-adopt':
                return {'adopted': list(adopted), 'exeChanged': exe_changed, 'versionAfter': '1.0.1', 'markerRecreated': False}
            if action == 'installed-identity':
                return {'bundledLinuxSha256': linux, 'bundledVersion': '1.0.1'}
            raise AssertionError('unexpected native call: %r' % (params,))
        pane = Fake(has_session=lambda tid: True, display=lambda fmt, tid=None: '1700000000 4242 77')
        tasks = {'a1': {'id': 'a1', 'state': 'idle', 'terminalId': 't9', 'worktreePath': str(project / 'tree')}}

        def rpc(method, params=None):
            if method == 'projects.trust_preview':
                return {'requiresApproval': False}
            if method == 'agents.create':
                return dict(tasks['a1'], state='preparing')
            if method == 'agents.get':
                return dict(tasks['a1'])
            if method == 'agents.list':
                return {'items': [dict(tasks['a1'])]}
            raise AssertionError('unexpected rpc: ' + method)
        sides = {'baseline': {'sha': B_SHA, 'version': '1.0.1'}, 'candidate': {'sha': C_SHA, 'version': '1.0.1'}}
        s = Fake(cases=list(cases), sides=sides, token='cccccccc-0a1b2c3d', stage_dir=stage, windows_stage='C:\\stage', evidence=run, ownership=run / 'ownership.json',
                 flow_name='update', args=Fake(update_shape='same-version'), outcome={'phases': []}, update_begun=False, counter=iter(range(1, 99)).__next__,
                 chains={'candidate': {'installerPath': str(installer), 'installerSha256': hashlib.sha256(installer.read_bytes()).hexdigest(),
                                       'linux': {'sha256': linux, 'source_sha': C_SHA}}},
                 matrix=evidence.initial({'candidate': {'sha': C_SHA, 'version': '1.0.1'}, 'baseline': {'sha': B_SHA, 'version': '1.0.1'}}, 'update', list(cases),
                                         answers(Q0=True)),
                 load=lambda: m, rpc=rpc, native=native, windows=lambda path: 'C:\\e\\' + Path(path).name, save=lambda: None, journal_since=lambda t0: [],
                 install=lambda side: calls.append(('install', side, None)), set_phase=lambda side: calls.append(('phase', side, None)),
                 instance=lambda side: (calls.append(('instance', side, None)), {'status': 'PASS', 'sourceSha': daemon_sha, 'binarySha256': linux,
                                                                                 **dict(zip(('runningPid', 'invocationId'), daemon_after or ()))})[1],
                 seal_after_launch=lambda reseal: calls.append(('reseal', reseal, None)),
                 prod_compare=lambda name: {'prodUnchanged': True}, ended=[])
        s.matrix['gates']['installer'] = {'status': 'PASS'}
        s.observed = lambda name, operation, needs=(): (lambda value: (common.dump(run / (name + '.json'), value), value)[1])(operation())
        baseline_proof = {'status': 'PASS', 'sourceSha': B_SHA, 'binarySha256': linux, **dict(zip(('runningPid', 'invocationId'), daemon_before or ()))}
        s.launch_and_prove = lambda side, reseal=False, **launch: (calls.append(('launch', side, launch)), (baseline_proof, {}))[1]
        s.live = lambda: Fake(pane=pane, end=lambda case, agent_id: s.ended.append(agent_id))
        for name in ('case_result', 'guarded', 'pending', 'run_case'):
            setattr(s, name, (lambda method: lambda *a, **k: method(s, *a, **k))(getattr(driver.Session, name)))
        samples = [{(10, '5')}, set(), {(20, '9')}]

        class Sampler:
            def start(self):
                return self

            def result(self):
                changes = [(1.0, samples[0]), (2.0, samples[1]), (4.5, samples[2])]
                return {'loops': 3, **update_flow.connection_gap(changes if gap else changes[:2])}
        boots = iter([{'bootId': 'b', 'uptimeSeconds': 10.0, 'pid1Start': '3'}, {'bootId': 'b', 'uptimeSeconds': 70.0, 'pid1Start': '3'}])
        with patch.object(w1_windows, 'drvfs', lambda path: install), patch.object(daemon_rows, 'require_lock', NO_LOCK):
            flow = update_flow.run(s, clock=FakeClock(), sampler=Sampler, witness=lambda: next(boots))
        return s, flow, calls, install, app

    def test_update_run_on_a_scripted_session(self):
        s, flow, calls, install, app = self.session()
        self.assertEqual({case: row['status'] for case, row in s.matrix['cases'].items()}, {'UP1': 'PASS', 'UP2': 'PASS', 'A7': 'NOT_RUN', 'M4': 'NOT_RUN'})
        up1 = s.matrix['cases']['UP1']
        self.assertEqual(set(up1['parts'].values()), {True})
        self.assertEqual(sorted(up1['parts']), ['connectionGapMeasured', 'daemonRecorded', 'distroUp', 'identity', 'installerRan', 'newAppStarted',
                                                'prodUnchanged', 'tmuxSurvived', 'version'])
        # Both builds bundle the same Linux binary here: the daemon is the same process, which is recorded and said, not failed.
        self.assertIs(up1['daemonReplaced'], False)
        self.assertEqual(up1['reason'], update_flow.SAME_DAEMON)
        kept = json.loads((s.evidence / 'cases' / 'UP1.json').read_text())
        self.assertEqual((kept['daemonReplaced'], kept['daemon']['before']['runningPid'], kept['daemon']['after']['invocationId']), (False, 4242, 'inv-1'))
        self.assertNotIn('version', up1['decidingParts'])  # same-version: both builds report 1.0.1
        self.assertTrue({'installerRan', 'identity'} <= set(up1['decidingParts']))
        how = json.loads((s.evidence / 'cases' / 'UP1.json').read_text())['identityHow']
        self.assertEqual((how['candidateLinuxReceiptSourceSha'], how['daemonProofSourceSha'], how['candidateSha'], how['relaunchedAppRefusedBaselineFixture']),
                         (C_SHA, C_SHA, C_SHA, True))
        self.assertEqual((up1['measurement']['connectionGapSeconds'], up1['measurement']['reportedVersion'], up1['shape']), (2.5, '1.0.1', 'same-version'))
        # The order: the baseline install, the launch with the port and the fixture, update-begin, the five commands, the watch, the adoption.
        names = [(c[0], c[1]) for c in calls]
        self.assertEqual(names[:2], [('install', 'baseline'), ('launch', 'baseline')])
        launch = calls[1][2]
        self.assertEqual((launch['UpdateFixture'], launch['CdpPort']), ('C:\\stage\\update', update_fixture.debug_port('cccccccc-0a1b2c3d')))
        self.assertEqual(update_fixture.check_fixture(Path(s.stage_dir) / 'update', B_SHA)['version'], '1.0.1')  # the running build is the baseline
        begin = names.index(('native-lifecycle.ps1', 'update-begin'))
        commands = [c[2] for c in calls if c[0] == 'native-cdp.ps1']
        self.assertLess(begin, names.index(('native-cdp.ps1', 'invoke')))
        self.assertEqual([c for i, c in enumerate(commands) if c != 'update_status' or i == 0 or commands[i - 1] != 'update_status'],
                         ['update_status', 'update_check', 'update_status', 'update_download', 'update_status', 'update_install_summary',
                          'update_install_confirm', 'update_status'])
        confirm = max(i for i, c in enumerate(calls) if c[2] == 'update_install_confirm')
        adopt = names.index(('native-lifecycle.ps1', 'update-adopt'))
        self.assertLess(confirm, names.index(('native-lifecycle.ps1', 'update-observe')))
        self.assertLess(names.index(('native-lifecycle.ps1', 'update-observe')), adopt)
        self.assertLess(adopt, names.index(('phase', 'candidate')))
        self.assertLess(names.index(('instance', 'candidate')), names.index(('reseal', True)))
        self.assertTrue(s.update_begun)
        self.assertEqual(s.ended, ['a1'])  # the owned task is ended through the product
        self.assertEqual([p.name for p in install.iterdir() if p.name.startswith('s7-foreign-')], [])  # exactly the planted set is gone
        for name in ('cases/UP1.json', 'cases/UP2.json', 'update-commands.json', 'update-observe.json', 'update-fixture.json', 'native-update.json',
                     'foreign-update-planted.json'):
            self.assertTrue((s.evidence / name).is_file(), name)
        self.assertEqual(json.loads((s.evidence / 'cases' / 'UP2.json').read_text())['comparison']['status'], 'PASS')

    def test_an_update_that_installed_nothing_fails_up1_and_leaves_up2_unrun(self):
        s, flow, calls, install, app = self.session(exe_changed=False)
        cases = s.matrix['cases']
        self.assertEqual((cases['UP1']['status'], cases['UP2']['status']), ('FAIL', 'NOT_RUN'))
        self.assertIn('installerRan', cases['UP1']['reason'])
        self.assertEqual(cases['UP2']['reason'], evidence.ROW_TEXT['UP2.noupdate'])
        self.assertEqual([p.name for p in install.iterdir() if p.name.startswith('s7-foreign-')], [])

    def test_up1_records_whether_the_daemon_was_replaced(self):
        replaced = update_flow.daemon_replaced
        same = {'runningPid': 10, 'invocationId': 'a'}
        self.assertIs(replaced(same, dict(same)), False)
        self.assertIs(replaced(same, {'runningPid': 11, 'invocationId': 'a'}), True)
        self.assertIs(replaced(same, {'runningPid': 10, 'invocationId': 'b'}), True)  # restarted, and the PID came back
        for before, after in ((same, {}), ({}, same), (same, {'runningPid': 10}), (same, None), ({'runningPid': 0, 'invocationId': ''}, same)):
            self.assertIsNone(replaced(before, after))
        # A swapped daemon: recorded true, a PASS without the note.
        s, flow, calls, install, app = self.session(daemon_after=(5151, 'inv-2'))
        row = s.matrix['cases']['UP1']
        self.assertEqual((row['status'], row['daemonReplaced'], row['reason'], row['parts']['daemonRecorded']), ('PASS', True, None, True))
        # Not recorded (a proof without the PID and InvocationID): never a PASS.
        for change in ({'daemon_before': None}, {'daemon_after': None}):
            s, flow, calls, install, app = self.session(**change)
            row = s.matrix['cases']['UP1']
            self.assertEqual((row['status'], row['daemonReplaced'], row['parts']['daemonRecorded']), ('FAIL', None, False), change)
            self.assertIn('daemonRecorded', row['reason'])
        # A failing run that kept the same daemon says both.
        s, flow, calls, install, app = self.session(gap=False)
        reason = s.matrix['cases']['UP1']['reason']
        self.assertIn('connectionGapMeasured', reason)
        self.assertTrue(reason.endswith(update_flow.SAME_DAEMON))

    def test_up1_never_passes_on_a_part_that_was_not_seen(self):
        """Item 13: none or two relaunched apps, an app that does not answer, no measured gap, or a build that cannot be
        told from the baseline. Each is a FAIL of UP1, never a PASS."""
        for change, part in (({'adopted': ()}, 'newAppStarted'), ({'adopted': ({'pid': 7}, {'pid': 8})}, 'newAppStarted'),
                             ({'answers_after': False}, 'newAppStarted'), ({'gap': False}, 'connectionGapMeasured'),
                             ({'refuses_fixture': False}, 'identity'), ({'daemon_sha': B_SHA}, 'identity'), ({'exe_changed': False}, 'installerRan')):
            s, flow, calls, install, app = self.session(**change)
            row = s.matrix['cases']['UP1']
            self.assertEqual(row['status'], 'FAIL', change)
            self.assertIs(row['parts'][part], False, change)
            self.assertIn(part, row['reason'], change)
            self.assertEqual([p.name for p in install.iterdir() if p.name.startswith('s7-foreign-')], [], change)  # the planted set is removed all the same

    def test_a_refused_fixture_ends_before_any_install(self):
        s, flow, calls, install, app = self.session(app=UpdateApp(enabled=False))
        cases = s.matrix['cases']
        self.assertEqual(cases['UP1']['status'], 'FAIL')
        self.assertIn('did not take the update fixture', cases['UP1']['reason'])
        self.assertNotIn('update_install_confirm', [c[2] for c in calls])
        self.assertNotIn(('native-lifecycle.ps1', 'update-observe'), [(c[0], c[1]) for c in calls])
        self.assertTrue(s.update_begun)  # teardown still adopts before the stop: update-begin was recorded
        self.assertEqual(cases['UP2']['status'], 'NOT_RUN')
        self.assertEqual(s.ended, ['a1'])
