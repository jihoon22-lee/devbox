from pathlib import Path
from unittest.mock import patch
import a4_windows_service
import agents_live
import common
import driver
import evidence
import json
import shutil
import subprocess
import teardown
import tempfile
import threading
import tomllib
import unittest
import validate
import w1_windows
import wsl_daemon
from test_s7_support import BASE, Fake, FakeClock, FakeListener, wsl_owned


class DriverUnits(unittest.TestCase):
    def test_merge_manifest_keeps_the_seal(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'ownership-owned-x.json'
            staged = {'token': 'owned-x', 'sealedPaths': [], 'projectIds': [], 'runIds': []}
            common.dump(path, staged)
            owned = json.loads(path.read_text())
            common.dump(path, dict(staged, sealedPaths=[{'path': '/a', 'kind': 'directory'}], runIds=['r1']))
            owned['projectIds'].append('p1')
            driver.merge_manifest(path, owned)
            disk = json.loads(path.read_text())
            self.assertEqual((len(disk['sealedPaths']), disk['projectIds'], disk['runIds']), (1, ['p1'], ['r1']))
            a4 = {'nonce': 'n'}
            owned['a4'] = a4
            driver.merge_manifest(path, owned)
            self.assertIs(owned['a4'], a4)
            a4['unrelated'] = {'pid': 7}
            driver.merge_manifest(path, owned)
            self.assertEqual(json.loads(path.read_text())['a4']['unrelated'], {'pid': 7})
            with self.assertRaises(ValueError):
                driver.merge_manifest(path, {'token': 'owned-y'})

    def test_classify(self):
        step = wsl_daemon.StepFailed('x', {'step': 'setup'}, {})
        self.assertEqual(driver.classify(step)[0::2], ('FAIL', {'step': 'setup'}))
        for error, status in ((agents_live.StopPrompt('u'), 'NOT_RUN'), (agents_live.BudgetExceeded('b'), 'NOT_RUN'),
                              (evidence.Unavailable('u'), 'NOT_RUN'), (RuntimeError('r'), 'FAIL'), (TimeoutError('t'), 'FAIL')):
            self.assertEqual(driver.classify(error)[0], status, repr(error))
        self.assertTrue(driver.classify(TimeoutError('t'))[2]['timeout'])

    def test_probe_marker(self):
        marker = '$s=[DevboxObservation]::Observe([string]$a.jobName,[uint32]$a.pid'
        self.assertEqual(driver.probe_marker('long shared header\n' + marker + ',rest)'), marker)
        with self.assertRaises(ValueError):
            driver.probe_marker('a\nb\n')

    def test_w1_helpers(self):
        self.assertEqual(str(w1_windows.drvfs('C:\\Users\\u\\AppData\\Local\\x')), '/mnt/c/Users/u/AppData/Local/x')
        self.assertEqual(w1_windows.spaced([0, 60, 120])[0], True)
        self.assertEqual(w1_windows.spaced([0, 30, 60])[0], False)
        self.assertEqual(w1_windows.exit_code({'exit': {'code': 7}}), 7)


class Validate(unittest.TestCase):
    def test_forbidden_raw_and_list_forms(self):
        self.assertEqual(validate.scan_forbidden({'ok.py': 'x = 1\n'}), [])
        for source in ("run(['git', 'push'])\n", "x = 'winget install'\n", "run(['systemctl', '--user', 'disable', 'u'])\n", "# SendInput\n",
                       "p = '" + validate.SCRATCH + "x'\n"):
            self.assertTrue(validate.scan_forbidden({'bad.py': source}), source)
        self.assertTrue(validate.scan_forbidden({'bad.ps1': '-ExecutionPolicy Bypass'}))

    def test_powershell_matching_ignores_case(self):
        for needle in validate.FORBIDDEN:
            self.assertTrue(validate.scan_forbidden({'example.ps1': needle.swapcase()}))

    def test_gh_only_read_only_api(self):
        self.assertEqual(validate.scan_gh({'d.py': "command([GH, 'api', f'repos/{REPO}/actions/runs/{i}'])\n"}), [])
        good = "(GH, 'api', f'repos/{REPO}/actions/runs/{i}')"
        self.assertEqual(validate.scan_gh({'d.py': good}), [])
        self.assertTrue(validate.scan_gh({'d.py': "(GH, 'invalid')"}))
        for source in ("command([GH, 'run', 'list'])\n", "command(['gh', 'api', f'repos/{REPO}/pulls', '-X', 'POST'])\n"):
            self.assertTrue(validate.scan_gh({'d.py': source}), source)

    def test_tool_paths(self):
        self.assertTrue(validate.scan_tool_paths({'x.py': "p = home / '.claude.json'\n"}))
        self.assertTrue(validate.scan_tool_paths({'x.py': "p = home / '.claude' / 'settings.json'\n"}))
        self.assertTrue(validate.scan_tool_paths({'agent_pane.py': "def trust_probe(home):\n    open(home / '.claude.json', 'w')\n"}))
        self.assertTrue(validate.scan_tool_paths({'agent_pane.py': "def trust_probe(home):\n    (home / '.bashrc').write_text('x')\n"}))
        self.assertEqual(validate.scan_tool_paths({'agent_pane.py': "def trust_probe(home):\n    open(home / '.claude.json', 'rb')\n"}), [])
        self.assertTrue(validate.scan_tool_paths({'x.ps1': '$p = "$HOME\\.claude.json"'}))

    def test_only_the_pinned_conversation_box_can_bind_tool_state_and_launch_tmux(self):
        allowed = wsl_owned.READ_ONLY | wsl_owned.OWNED_MUTATIONS
        name = 'conversation_box.py'
        box = validate.helpers()[name]
        self.assertEqual(validate.scan_tool_paths({name: box}), [])
        self.assertEqual(validate.scan_allowlists({name: box}, allowed), [])
        self.assertTrue(validate.scan_tool_paths({'other.py': box}))
        self.assertTrue(validate.scan_allowlists({'other.py': box}, allowed))
        self.assertTrue(validate.scan_tool_paths({name: box.replace("'.pi'", "'.config'")}))
        self.assertTrue(validate.scan_tool_paths({name: box + "\nopen(STATE[0])\n"}))
        self.assertTrue(validate.scan_allowlists({name: box.replace("'-D'", "'kill-server'")}, allowed))

    def test_allowlists(self):
        allowed = wsl_owned.READ_ONLY | wsl_owned.OWNED_MUTATIONS
        self.assertTrue(validate.scan_allowlists({'x.py': "rpc('projects.remove', {})\n"}, allowed))
        self.assertTrue(validate.scan_allowlists({'x.py': "self.rpc('tools.support_bundle', {})\n"}, allowed))
        self.assertTrue(validate.scan_allowlists({'x.py': "client.call('devbox_agent_stop', {})\n"}, allowed))
        self.assertTrue(validate.scan_allowlists({'x.py': "run(['tmux', 'kill-server'])\n"}, allowed))
        self.assertTrue(validate.scan_allowlists({'agent_pane.py': "class Pane:\n    def k(self):\n        self._tmux(['kill-session', '-t', 'x'])\n"}, allowed))
        self.assertEqual(validate.scan_allowlists({'x.py': "rpc('agents.get', {'id': i})\n"}, allowed), [])
        self.assertEqual(validate.scan_allowlists(validate.helpers(), allowed), [])

    def test_wsl_purity(self):
        sources = dict(validate.helpers())
        sources['daemon_rows.py'] = 'from common import ps_command\n'
        self.assertTrue(validate.scan_wsl_modules(sources))
        sources['daemon_rows.py'] = "import w1_windows\n"
        self.assertTrue(validate.scan_wsl_modules(sources))
        sources['daemon_rows.py'] = "x = 'native-observe.ps1'\n"
        self.assertTrue(validate.scan_wsl_modules(sources))
        findings, methods = validate.scan_driver_wsl_paths('\n'.join((BASE / file).read_text() for file in validate.DRIVER_MODULES))
        self.assertEqual(findings, [])
        self.assertIn('wave_w', methods)
        self.assertNotIn('windows_flow', methods)
        self.assertNotIn('native_teardown', methods)
        synthetic = ('class Session:\n    def wsl_flow(self):\n        self.helper()\n    def helper(self):\n        self.native("x")\n'
                     '    def teardown(self):\n        native_flow = False\n        if native_flow:\n            self.native("y")\n'
                     '    def close_mcp(self):\n        pass\n    def native(self, s):\n        pass\n')
        self.assertTrue(validate.scan_driver_wsl_paths(synthetic)[0])
        self.assertEqual(validate.scan_driver_wsl_paths(synthetic.replace('self.native("x")', 'pass'))[0], [])

    def test_manifest_excludes_docs_tests_and_approvals(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ('README.md', 'test_s7_harness.py', 'review-approval.json', 'helper-manifest.json', 'driver.py', 'answers.json', 'x.json.tmp'):
                (Path(tmp) / name).write_text('x')
            (Path(tmp) / 'runs').mkdir()
            self.assertEqual(sorted(validate.manifest_files(tmp)), ['answers.json', 'driver.py'])

    def test_fixture_check(self):
        rows = validate.check_fixture()
        self.assertEqual(sorted(rows), ['MCPAPP', 'windows', 'windows-upgrade', 'wsl', 'wsl-upgrade'])
        self.assertEqual(rows['MCPAPP'], ['P-TOOLS'])


class A4NonBlockingStart(unittest.TestCase):
    """Run-1 A4 FAIL: runtime.start awaits readiness, so its id must be recorded while it is still pending."""
    RID = 'ab' * 16

    def harness(self, start_behavior, runs_visible=lambda state: state['startCalled'].is_set()):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        project = Path(tmp.name) / 'P-A4'
        project.mkdir()
        m = {'token': 'owned-123456abcdef', 'projectPaths': {'P-A4': str(project)}, 'projectIds': [], 'runIds': [], 'windowsProcesses': [],
             'windowsRoot': 'C:\\dev\\devbox-s7-accept-x'}
        state = {'startCalled': threading.Event(), 'go': threading.Event(), 'disk': {'runIds': []}, 'gets': [], 'stops': [], 'calls': []}
        run_row = lambda ready=False: {'id': self.RID, 'projectId': 'p1', 'defId': m['a4ServiceId'], 'unit': 'devbox-accept-run-' + self.RID + '.service',
                                       'state': 'running', 'ready': ready}

        def save_manifest():
            state['disk'] = json.loads(json.dumps({k: m.get(k) for k in ('runIds', 'runUnits', 'projectIds')}))

        def rpc(method, params):
            state['calls'].append(method)
            if method == 'projects.add':
                return {'id': 'p1'}
            if method == 'projects.trust_preview':
                self.assertEqual(params, common.trust_context('p1', 'run'))  # item 5: the app's run context (useRunActions.tsx:35)
                return {'canonicalPath': str(project.resolve()), 'runDefinitions': [{'id': m['a4ServiceId']}], 'requiresApproval': False}
            if method == 'runtime.start':
                state['startCalled'].set()
                return start_behavior(state, run_row)
            if method == 'runtime.runs':
                return {'items': [run_row(state['go'].is_set())] if runs_visible(state) else []}
            if method == 'runtime.get':
                self.assertIn(params['runId'], state['disk']['runIds'])
                return {'run': run_row(state['go'].is_set())}
            if method == 'runtime.stop':
                state['stops'].append(params['runId'])
                return {'state': 'stopped'}
            raise AssertionError(method)

        def set_event(name):
            if name == m['a4']['go']:
                state['go'].set()
            return {'set': True}
        patches = [patch.object(a4_windows_service, 'time', FakeClock()), patch.object(a4_windows_service, 'LineProcess', FakeListener),
                   patch.object(a4_windows_service, 'set_event', set_event),
                   patch.object(a4_windows_service, 'port_owner', lambda port, b64: {'rows': [{'pid': 20, 'creation': '21', 'ours': True}]}),
                   patch.object(a4_windows_service, 'read_root_identity', lambda m, a4, rpc, rid: {'pid': 10, 'creationTime': '11', 'directory': 'C:\\dev\\x'}),
                   patch.object(a4_windows_service, 'identity_states', lambda pairs, timeout=40: {pairs[0][0]: 'absent'}),
                   patch.object(a4_windows_service, 'stop_exact', side_effect=AssertionError('no stop needed')),
                   # the fixture commit and wslpath go through common.run_checked, which needs a finished process
                   patch.object(subprocess, 'run', lambda argv, **k: subprocess.CompletedProcess(argv, 0, b'', b''))]
        for item in patches:
            item.start()
            self.addCleanup(item.stop)
        row = a4_windows_service.run(m, save_manifest, rpc, None, lambda name, value: None)
        return row, m, state

    def test_run_id_recorded_while_start_pending_then_pass(self):
        def blocking(state, run_row):
            self.assertTrue(state['go'].wait(10))
            return run_row(True)
        row, m, state = self.harness(blocking)
        self.assertEqual(row['status'], 'PASS', row.get('reason'))
        self.assertEqual(m['runIds'], [self.RID])
        self.assertTrue(row['startPendingAtRecord'])
        self.assertEqual(state['stops'], [self.RID])
        self.assertTrue(m['a4ServiceId'].startswith('s7win'))

    def test_start_error_is_fail_but_run_still_recorded_and_stopped(self):
        def not_ready(state, run_row):
            raise RuntimeError('{"code": "runtime.not_ready"}')
        row, m, state = self.harness(not_ready, runs_visible=lambda state: True)
        self.assertEqual(row['status'], 'FAIL')
        self.assertEqual((m['runIds'], state['stops']), ([self.RID], [self.RID]))

    def test_project_toml_and_deadline(self):
        a4 = a4_windows_service.plan('owned-123456abcdef')
        service = tomllib.loads(a4_windows_service.project_toml(a4, 50123))['service'][0]
        self.assertEqual((service['id'], service['target'], service['ports_hint']), (a4['serviceId'], 'windows', [50123]))
        self.assertIn('Local\\Devbox.S7A4.', a4['go'])
        self.assertEqual(service['ready_timeout_sec'], common.A4_READY_TIMEOUT_SEC)
        self.assertGreater(common.rpc_deadline('runtime.start'), common.A4_READY_TIMEOUT_SEC)
        self.assertEqual(common.rpc_deadline('runtime.get'), 15)


class ProdScope(unittest.TestCase):
    LEGACY = 'C:\\Users\\U\\AppData\\Local\\Devbox\\integration'

    PROD_EXE = 'C:\\Users\\U\\AppData\\Local\\Devbox\\Devbox.exe'
    RUNNING = ({'pid': 4120, 'path': PROD_EXE, 'startedUtc': '2026-11-25T01:02:03.0000000Z'},)
    COMMAND = '"' + PROD_EXE + '" "%1"'

    def fingerprint(self, legacy_hash='A', core_hash='B', processes=RUNNING, command=COMMAND, live=True):
        windows = {'installs': [{'root': 'C:\\Users\\U\\AppData\\Local\\Devbox', 'exists': True, 'files': [
            {'path': 'C:\\Users\\U\\AppData\\Local\\Devbox\\catalog.json', 'sha256': core_hash},
            {'path': 'C:\\Users\\U\\AppData\\Local\\Devbox\\integration\\wsl-desktop\\v1\\summary.json', 'sha256': legacy_hash}]}], 'protocol': True}
        if live:
            windows.update(processes=[dict(row) for row in processes], protocolCommand=command)
        return {'wsl': {'files': [1]}, 'windows': windows}

    def test_prod_process_and_protocol_are_their_own_difference_kinds(self):
        """1.0.1: the user's running prod app is prod. A prod process that is gone, restarted or new, and a changed
        devbox:// command, each fail the comparison under their own name, with both sides kept."""
        same = teardown.compare_prod(self.fingerprint(), self.fingerprint())
        self.assertEqual((same['prodUnchanged'], same['differenceKinds'], same['prodProcessChanged'], same['prodProtocolChanged']), (True, [], False, False))
        self.assertTrue(teardown.compare_prod(self.fingerprint(processes=()), self.fingerprint(processes=()))['prodUnchanged'])  # no prod app at all
        restarted = dict(self.RUNNING[0], startedUtc='2026-11-25T09:00:00.0000000Z')
        other = {'pid': 9001, 'path': self.PROD_EXE, 'startedUtc': '2026-11-25T09:30:00.0000000Z'}
        for after, gone, started in (((), 1, 0), ((restarted,), 1, 1), ((self.RUNNING[0], other), 0, 1), ((other,), 1, 1)):
            result = teardown.compare_prod(self.fingerprint(), self.fingerprint(processes=after))
            self.assertEqual((result['prodUnchanged'], result['differenceKinds']), (False, ['prodProcessChanged']), after)
            self.assertEqual((len(result['prodProcesses']['gone']), len(result['prodProcesses']['started'])), (gone, started), after)
            self.assertEqual((result['prodProcesses']['before'], result['prodProcesses']['after']), ([dict(self.RUNNING[0])], [dict(r) for r in after]))
        command = teardown.compare_prod(self.fingerprint(), self.fingerprint(command='"C:\\other\\Devbox.exe" "%1"'))
        self.assertEqual((command['prodUnchanged'], command['differenceKinds']), (False, ['prodProtocolChanged']))
        self.assertEqual(command['prodProtocolCommand']['before'], self.COMMAND)
        self.assertEqual(teardown.compare_prod(self.fingerprint(), self.fingerprint(command=None))['differenceKinds'], ['prodProtocolChanged'])
        # A fingerprint without the two fields (an older helper) proves nothing about the running prod app.
        for before, after in ((self.fingerprint(live=False), self.fingerprint(live=False)), (self.fingerprint(), self.fingerprint(live=False))):
            old = teardown.compare_prod(before, after)
            self.assertEqual((old['prodUnchanged'], old['differenceKinds']), (False, ['prodProcessChanged', 'prodProtocolChanged']))
        wsl_only = teardown.compare_prod({'wsl': {'files': [1]}}, {'wsl': {'files': [1]}})
        self.assertTrue(wsl_only['prodUnchanged'])  # the WSL-only flows have no Windows side
        # M4 and A6 read it through finalize; the update flow's check through Session.prod_compare.
        ops = {'quit': lambda: {'stopped': True}, 'assert_stopped': lambda: {'stopped': True}, 'wsl_cleanup': lambda: {'status': 'PASS'},
               'windows_cleanup': lambda: {'state': 'ok'}, 'fingerprint_wsl': lambda: {'files': [1]},
               'fingerprint_windows': lambda: self.fingerprint(processes=())['windows'], 'stage_cleanup': lambda: {'status': 'PASS'}}
        out = teardown.finalize({'status': 'EXECUTED'}, {'ownership': 'o', 'launched': True, 'installed': True, 'staged': True}, self.fingerprint(), ops,
                                lambda n, v: None)
        self.assertEqual((out['status'], out['prodComparison']['status'], out['prodComparison']['differenceKinds']), ('FAIL', 'FAIL', ['prodProcessChanged']))
        self.assertEqual(driver.m4_decision(out, True)[0], 'FAIL')
        stub = Fake(before=self.fingerprint(), native=lambda script, **kw: self.fingerprint(processes=())['windows'], evidence=Path(tempfile.mkdtemp()),
                    legacy_prefixes=[])
        self.addCleanup(shutil.rmtree, str(stub.evidence))
        with patch.object(driver.wsl_owned, 'fingerprint', lambda: {'files': [1]}):
            with self.assertRaisesRegex(RuntimeError, 'Prod fingerprint changed .after-update.'):
                driver.Session.prod_compare(stub, 'after-update')

    def test_legacy_writer_reported_not_dropped(self):
        result = teardown.compare_prod(self.fingerprint(), self.fingerprint(legacy_hash='C'), [self.LEGACY])
        self.assertTrue(result['prodUnchanged'] and result['legacyExternalWriterChanged'])
        self.assertFalse(teardown.compare_prod(self.fingerprint(), self.fingerprint(legacy_hash='C'))['prodUnchanged'])
        self.assertFalse(teardown.compare_prod(self.fingerprint(), self.fingerprint(core_hash='X'), [self.LEGACY])['prodUnchanged'])
        for bad in ['C:\\Users\\U\\AppData\\Local\\Devbox', 'C:\\Users\\U\\AppData\\Local\\Devbox\\integration\\..', 'D:\\x\\Devbox\\integration']:
            with self.assertRaises(ValueError, msg=bad):
                teardown.split_legacy(self.fingerprint()['windows'], [bad])

    def test_windows_finalize(self):
        ops = {'quit': lambda: {'stopped': True}, 'assert_stopped': lambda: {'stopped': True}, 'wsl_cleanup': lambda: {'status': 'PASS'},
               'windows_cleanup': lambda: {'state': 'ok'}, 'fingerprint_wsl': lambda: {'files': [1]},
               'fingerprint_windows': lambda: self.fingerprint(legacy_hash='C')['windows'], 'stage_cleanup': lambda: {'status': 'PASS'}}
        context = {'ownership': 'o', 'launched': True, 'installed': True, 'staged': True, 'legacyExternalPrefixes': [self.LEGACY]}
        out = teardown.finalize({'status': 'EXECUTED'}, context, self.fingerprint(), ops, lambda n, v: None)
        self.assertEqual((out['status'], out['prodComparison']['status'], out['legacyExternalWriterChanged']), ('EXECUTED', 'PASS', True))
        ops['assert_stopped'] = lambda: (_ for _ in ()).throw(RuntimeError('alive'))
        ops['stage_cleanup'] = lambda: self.fail('the stage is never touched without a proven stop')
        out = teardown.finalize({'status': 'EXECUTED'}, dict(context, retainedResources=['r'], stageDirectory='/mnt/c/stage-x'), self.fingerprint(), ops,
                                lambda n, v: None)
        self.assertEqual(out['status'], 'FAIL')
        self.assertEqual([r['status'] for r in out['cleanup'] if r['action'] in ('wsl', 'windows', 'stage')], ['NOT_RUN', 'NOT_RUN', 'NOT_RUN'])
        self.assertEqual((out['stageCleanup']['removed'], out['stageCleanup']['retained']), (False, True))
        self.assertIn('/mnt/c/stage-x', out['retainedResources'])

    def test_finalize_after_a_failing_quit_in_the_update_flow(self):
        """Item 13: the update flow's quit (adopt, stop, observe) failed. With a stop that cannot be proven nothing is
        uninstalled or removed; with a proven stop the cleanup goes on, and the run is FAIL either way."""
        calls = []

        def op(name, value=None, error=None):
            def run():
                calls.append(name)
                if error:
                    raise RuntimeError(error)
                return value
            return run
        base = {'quit': op('quit', error='After 3 rounds of update-adopt and stop-owned an owned process may still run'),
                'wsl_cleanup': op('wsl', {'status': 'PASS'}), 'windows_cleanup': op('windows', {'state': 'ok'}), 'fingerprint_wsl': lambda: {'files': [1]},
                'fingerprint_windows': lambda: self.fingerprint()['windows'], 'stage_cleanup': op('stage', {'status': 'PASS'})}
        context = {'ownership': 'o', 'launched': True, 'installed': True, 'staged': True, 'stageDirectory': '/mnt/c/stage-x', 'retainedResources': ['install'],
                   'windowsResources': ['install']}
        unproven = dict(base, assert_stopped=op('assert', error='An update runner or installer of the owned app is still running; preserve and report'))
        out = teardown.finalize({'status': 'EXECUTED'}, context, self.fingerprint(), unproven, lambda n, v: None)
        self.assertEqual(calls, ['quit', 'assert'])
        self.assertEqual({r['action']: r['status'] for r in out['cleanup'] if r['action'] in ('quit', 'native-stopped-precondition', 'wsl', 'windows', 'stage')},
                         {'quit': 'FAIL', 'native-stopped-precondition': 'FAIL', 'wsl': 'NOT_RUN', 'windows': 'NOT_RUN', 'stage': 'NOT_RUN'})
        self.assertEqual(out['status'], 'FAIL')
        self.assertTrue({'install', '/mnt/c/stage-x'} <= set(out['retainedResources']))
        self.assertEqual(driver.m4_decision(out, True)[0], 'FAIL')
        del calls[:]
        proven = dict(base, assert_stopped=op('assert', {'stopped': True}))
        out = teardown.finalize({'status': 'EXECUTED'}, context, self.fingerprint(), proven, lambda n, v: None)
        self.assertEqual(calls, ['quit', 'assert', 'wsl', 'windows', 'stage'])
        self.assertEqual(out['status'], 'FAIL')  # the failed quit row stays a FAIL
