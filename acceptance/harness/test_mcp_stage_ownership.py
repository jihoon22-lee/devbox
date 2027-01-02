"""Exercise the driver from the original private stage through MCP Apps admission and teardown."""
from contextlib import ExitStack
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from common import dump
import driver
import driver_cleanup
import driver_windows
import fixture
import mcp_app_probe as probe
from test_mcp_app_probe import CASES, PROJECT, native
from test_s7_support import C_SHA, WORKTREE
import view_fixture


class _Driver(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        unit = home / '.config/systemd/user'
        self.existing = unit / 'sockets.target.wants'
        self.existing.mkdir(parents=True)
        paths = [self.existing / 'devbox-accept@accept.socket', home / '.config/devbox-accept', unit / 'devbox-accept@.socket']
        for key, value in dict(HOME=home, UNIT=unit, AGENT_SOCKETS=home / 'sockets', FIXTURE_PARENT=home).items():
            stack.enter_context(patch.object(fixture, key, value))
        absent = dict(absentPaths=[str(p) for p in paths], units={}, runtimeUnits=[])
        for key, value in dict(require_lock=None, inspect_accept_absent=absent, absent_parents=[],
                               runs_dir=home / 'runs', accept_paths=paths).items():
            stack.enter_context(patch.object(fixture, key, return_value=value))
        stack.enter_context(patch.object(probe, 'require_lock'))
        stack.enter_context(patch.object(driver.wsl_owned, 'UNIT', unit))
        stack.enter_context(patch.object(driver.wsl_owned, 'accept_paths', return_value=paths))
        source = Path(WORKTREE) / view_fixture.MCP_SOURCE
        stack.enter_context(patch.object(view_fixture, 'git', return_value=source.read_bytes()))
        stack.enter_context(patch.object(driver.wsl_daemon, 'scripts', return_value=dict(sha256={})))

        s = self.session = driver.Session.__new__(driver.Session)
        s.root = home
        s.args = SimpleNamespace(candidate_sha=C_SHA, worktree=WORKTREE)
        s.flow_name, s.cases, s.answers = 'fresh', CASES[:], dict(Q0=True)
        s.local, s.token = r'C:\Local', C_SHA[:8] + '-11111111'
        s.evidence = home / 'runs' / s.token
        (s.evidence / 'cases').mkdir(parents=True)
        s.outcome = dict(status='EXECUTED', phases=[])
        s.coordinator = driver.Coordinator(s.outcome, lambda: None)
        self.linux = dict(source_sha=C_SHA, version='1.2.0', sha256='a' * 64)
        s.chains, s.scripts = dict(candidate=dict(linux=self.linux)), {}
        s.sides = dict(candidate=dict(sha=C_SHA, version='1.2.0'))
        s.binding = dict(candidate=dict(s.sides['candidate'], files={driver.wsl_daemon.DEPLOY_CORE: 'bound'}))
        s.before = dict(wsl={'fixture': 'unchanged'}, windows=dict(processes=[], protocolCommand=None))
        s.legacy_prefixes, s.update_begun = [], False
        s.worktree_stat, s.start_tick = None, 0
        s.ownership, s.stage_dir = None, None
        s.launched = s.installed = False
        s.matrix = dict(cases=dict(A1=dict(status='PASS'), A2=dict(status='PASS', measurement=dict(instrumented=False))),
                        gates={key: dict(status='PASS') for key in driver.ev.gates_for('fresh', 'MCPAPP')})
        s.windows, s.case_result, s.a7_result = str, Mock(), Mock()
        s.rpc = Mock(side_effect=lambda name, params=None: driver.wsl_owned.rpc_owned(s.ownership, name, params, call=self.reply))
        self.projects = []
        self.install = s.local + '\\DevboxAccept-s7-' + s.token
        self.preflight = dict(channel='accept', acceptAbsent=True, sourceSha=C_SHA, installPath=self.install,
                              windowsRoot=r'C:\dev\devbox-s7-accept-' + s.token, appLocalData='owned-local', appRoamingData='owned-roaming')
        dump(s.evidence / 'native-preflight.json', self.preflight)
        self.assertIn(self.existing, fixture.parent_candidates())
        s.native = Mock(return_value=native('result', 'desktop-input'))

    def reply(self, m, method, params):
        if method == 'projects.add':
            self.projects.append(dict(id=PROJECT, path=params['path']))
            return self.projects[-1]
        if method == 'projects.list':
            return dict(items=self.projects[:])
        self.assertIn(method, ('agents.list', 'runtime.runs'))
        return dict(items=[])

    def candidate(self):
        s = self.session
        s.installed = s.launched = True
        s.set_phase('candidate')
        staged = fixture.verify_staged(s.load())
        dump(s.evidence / 'instance-proof-candidate.json',
             dict(status='PASS', phase='candidate', sourceSha=C_SHA, version=self.linux['version'], instance='accept',
                  binarySha256=self.linux['sha256'], runningBinaryPinned=True, staged=staged))
        # Exercise the same seal and admission boundary as an installed launch.
        # If it fails, expire the retry deadline immediately in this test.
        with patch.object(driver_windows, 'time', SimpleNamespace(monotonic=Mock(side_effect=[0, 121]))):
            s.seal_after_launch(False)
        dump(s.evidence / 'native-launch-candidate.json',
             dict(pid=31, cdpPort=0, updateFixture='', startedUtc='2027-01-01T00:00:00Z', executable=self.install + '\\Devbox.exe'))
        dump(s.evidence / 'sc2-candidate.json', dict(firstDataPainted=[dict(run='31', visible='true', elapsed_ms=50)]))

    def finish(self, lost):
        s = self.session
        actions = []

        def observe(script, **params):
            action = params['Action']
            actions.append(action)
            return {'stop-owned': dict(stopped=True), 'assert-stopped': dict(stopped=True), 'uninstall': dict(status='PASS'),
                    'fingerprint': s.before['windows'], 'preflight': dict(acceptAbsent=True)}[action]

        s.native.side_effect = observe
        with ExitStack() as stack:
            guarded = []
            for obj, name in [(driver.wsl_owned, 'seal'), (driver.wsl_owned, 'reseal'), (driver.wsl_owned, 'cleanup'),
                              (driver_cleanup, 'cleanup_stage'), (driver_cleanup.foreign_files, 'plant')]:
                if name == 'seal' and not lost:
                    continue  # The real seal only sees paths under this test's private home.
                guarded.append(stack.enter_context(patch.object(obj, name, return_value=dict(status='PASS'))))
            stack.enter_context(patch.object(driver.wsl_owned, 'fingerprint', return_value=s.before['wsl']))
            stack.enter_context(patch.object(driver_cleanup, 'inspect_accept_absent', return_value=dict(acceptAbsent=True)))
            stack.enter_context(patch.object(driver_cleanup, 'worktree_orphans', return_value=dict(status='PASS')))
            stack.enter_context(patch('w1_windows.drvfs', return_value=s.evidence / 'owned-install'))
            s.teardown()
        out = json.loads((s.evidence / 'driver-result.json').read_text())
        self.assertEqual(out['prodComparison']['status'], 'PASS')
        self.assertEqual(out['prodComparison']['sides'], ['wsl', 'windows'])
        cases = {call.args[0]: call.args[1] for call in s.case_result.call_args_list}
        if lost:
            self.assertEqual(actions, ['fingerprint'])
            for operation in guarded:
                operation.assert_not_called()
            self.assertEqual((cases['A6'], cases['M4'], cases['A7'], out['status']), ('FAIL', 'FAIL', 'NOT_RUN', 'FAIL'))
            self.assertTrue(out['retainedResources'])
            self.assertNotIn('private-sentinel', json.dumps(out))
        elif not s.installed:
            self.assertEqual(actions, ['fingerprint', 'preflight'])
            cleanup = {row['action']: row['status'] for row in out['cleanup']}
            self.assertEqual((cleanup['wsl'], cleanup['windows'], cleanup['stage']), ('PASS', 'NOT_RUN', 'NOT_RUN'))
            self.assertEqual(cleanup['accept-absent-after'], 'PASS')
            self.assertFalse(out.get('mcpOwnershipLost'))
            self.assertEqual(out['phases'][0]['status'], 'FAIL')
            # No A1 installation and no native uninstall. Successful WSL cleanup
            # and a clean comparison do not certify the interrupted Windows run.
            self.assertIn(self.install, out['retainedResources'])
            self.assertEqual((cases['A6'], cases['M4'], out['status']), ('FAIL', 'FAIL', 'FAIL'))
        else:
            self.assertEqual(actions, (['stop-owned'] if s.launched else []) +
                             ['assert-stopped', 'uninstall', 'fingerprint', 'preflight'])
            self.assertEqual((cases['A6'], cases['M4']), ('PASS', 'PASS'))
            self.assertFalse(out['retainedResources'])


class InterruptedStage(_Driver):
    def test_first_manifest_write_interrupted_keeps_the_partial_record_and_compares_production(self):
        s = self.session
        fragment = '{"private-sentinel":'

        def interrupted(value, stream, **options):
            stream.write(fragment)
            raise InterruptedError('Interrupted during the initial ownership write')

        with patch.object(fixture.json, 'dump', interrupted), self.assertRaises(InterruptedError):
            s.stage_fixture('windows', self.preflight)
        path, = s.evidence.glob('ownership-owned-*.json')
        self.assertEqual(path.read_text(), fragment)
        self.assertNotIn('stage-fixture', s.coordinator.completed)
        self.finish(lost=True)
        self.assertEqual(s.ownership, path)
        self.assertEqual(path.read_text(), fragment)
        self.assertFalse(fixture.AGENT_SOCKETS.exists())

    def test_failed_exclusive_creation_does_not_adopt_the_matching_existing_manifest(self):
        s = self.session
        nonce = '123456789abc'
        token = 'owned-' + nonce
        path = s.evidence / ('ownership-' + token + '.json')
        other = fixture.fixture_plan(C_SHA, token, 'windows', self.preflight['windowsRoot'], home=fixture.HOME, mcp_apps=True)
        other.update(flow='fresh', answers=dict(Q0=True), mcpCases=CASES[:], nativePreflight=self.preflight,
                     absentBefore=[str(p) for p in fixture.accept_paths()], absentParentsBefore=[str(self.existing)],
                     fixtureRootAbsentBefore=True, status='ownership-recorded-before-mutation')
        dump(path, other)
        original = path.read_bytes()
        with patch.object(fixture.uuid, 'uuid4', return_value=SimpleNamespace(hex=nonce)), self.assertRaises(FileExistsError):
            s.stage_fixture('windows', self.preflight)
        self.assertIsNone(s.ownership)
        self.finish(lost=True)
        self.assertIsNone(s.ownership)
        self.assertEqual(path.read_bytes(), original)
        self.assertFalse(Path(other['fixtureRoot']).exists())
        self.assertEqual(list(self.existing.iterdir()), [])

    def interrupt(self, dropin=False):
        s = self.session
        verify = fixture.verify_staged
        mkdir = Path.mkdir

        def stop_at_verify(m):
            verify(m)
            raise InterruptedError('Interrupted before stage completion')

        def stop_at_dropin(path, *args, **kwargs):
            if path == fixture.UNIT / 'devbox-accept@accept.service.d':
                raise InterruptedError('Interrupted while creating a drop-in')
            return mkdir(path, *args, **kwargs)

        during = patch.object(Path, 'mkdir', stop_at_dropin) if dropin else patch.object(fixture, 'verify_staged', stop_at_verify)
        with during, self.assertRaises(InterruptedError):
            s.stage_fixture('windows', self.preflight)
        for case in ('A1', 'A2'):
            s.matrix['cases'][case]['status'] = 'NOT_RUN'
        self.assertNotIn('stage-fixture', s.coordinator.completed)
        path, = s.evidence.glob('ownership-owned-*.json')
        m = json.loads(path.read_text())
        self.assertEqual(m['status'], 'ownership-recorded-before-mutation')
        self.assertEqual(m['absentParentsBefore'], [])
        self.assertTrue(m['mcpInputIdentity'])
        self.assertTrue(m['mcpProfileIdentity'])
        self.assertTrue(m['agentSocketIdentity'])
        fixture.check_root(m['fixtureRoot'], m['token'], m['sourceSha'])
        return path, m

    def test_final_stage_check_interrupted_then_parent_list_changed(self):
        path, changed = self.interrupt()
        changed['absentParentsBefore'].append(str(self.existing))
        dump(path, changed)
        self.finish(lost=True)
        self.assertEqual(json.loads(path.read_text()), changed)
        self.assertEqual(list(self.existing.iterdir()), [])

    def test_interrupted_dropin_cannot_adopt_a_link_to_the_original_record(self):
        path, original = self.interrupt(dropin=True)
        kept = path.rename(self.session.evidence / 'kept.json')
        path.symlink_to(kept)
        self.finish(lost=True)
        self.assertEqual(path.readlink(), kept)
        self.assertEqual(json.loads(kept.read_text()), original)

    def test_unchanged_interrupted_dropin_keeps_owned_cleanup(self):
        self.interrupt(dropin=True)
        self.finish(lost=False)

    def test_unchanged_interrupted_final_check_keeps_owned_cleanup(self):
        self.interrupt()
        self.finish(lost=False)


class StageOwnership(_Driver):
    def setUp(self):
        super().setUp()
        s = self.session
        s.stage_fixture('windows', self.preflight)
        self.assertEqual(s.load()['absentParentsBefore'], [])
        s.stage_dir = s.evidence / 'installer'

    def sealed(self):
        s = self.session
        runtime = Path(s.load()['configPath']).parent / 'accept'
        runtime.mkdir(mode=0o700)
        (runtime / 'env').write_text('private-sentinel')
        (runtime / 'tmux.conf').write_text('synthetic')
        self.candidate()
        m = s.load()
        self.assertIn('seal-owned-resources', s.coordinator.completed)
        self.assertIs(m['mcpRuntimeSealed'], True)
        self.assertEqual(set(m['mcpRuntimeIdentity']), {'accept', 'env', 'tmux.conf'})
        self.assertEqual(m['mcpRuntimeIdentity']['env'][1], (runtime / 'env').stat().st_ino)
        proof = json.loads((s.evidence / 'instance-proof-candidate.json').read_text())
        self.assertEqual(m['mcpRuntimeIdentity'], proof['staged']['mcpRuntimeIdentity'])
        self.assertTrue(m['sealedPaths'])
        seal = json.loads((s.evidence / 'seal-owned-resources.json').read_text())
        self.assertEqual(seal, dict(status='PASS', sealedPaths=m['sealedPaths']))
        return m

    def test_changed_sealed_paths_prevent_registration_and_cleanup(self):
        s = self.session
        changed = self.sealed()
        changed['sealedPaths'] = []
        dump(s.ownership, changed)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.rpc.assert_not_called()
        s.native.assert_not_called()
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), changed)

    def test_changed_runtime_identity_after_seal_cannot_use_ordinary_cleanup(self):
        s = self.session
        changed = self.sealed()
        changed['mcpRuntimeIdentity']['env'][1] += 1
        dump(s.ownership, changed)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.rpc.assert_not_called()
        s.native.assert_not_called()
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), changed)

    def test_a2_refusal_cannot_authorize_a_replaced_seal_and_matching_receipt(self):
        s = self.session
        changed = self.sealed()
        changed['sealedPaths'] = []
        dump(s.ownership, changed)
        dump(s.evidence / 'seal-owned-resources.json', dict(status='PASS', sealedPaths=[]))
        s.matrix['cases']['A2']['status'] = 'FAIL'
        # The installed flow never invokes the probe after a failed A2.
        self.finish(lost=True)

    def test_a2_refusal_with_the_original_nonempty_seal_still_cleans_up(self):
        self.sealed()
        self.session.matrix['cases']['A2']['status'] = 'FAIL'
        self.finish(lost=False)

    def test_preexisting_parent_added_between_stage_and_probe_is_not_adopted(self):
        self.candidate()
        s = self.session
        changed = s.load()
        changed['absentParentsBefore'].append(str(self.existing))
        dump(s.ownership, changed)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.rpc.assert_not_called()
        s.native.assert_not_called()
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), changed)
        self.assertEqual(list(self.existing.iterdir()), [])

    def test_an_interrupted_install_cannot_seal_a_replaced_parent_list(self):
        s = self.session
        s.installed = True
        s.outcome['phases'].append(dict(name='native-install-candidate', status='FAIL'))
        changed = s.load()
        changed['absentParentsBefore'].append(str(self.existing))
        dump(s.ownership, changed)
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), changed)
        self.assertEqual(list(self.existing.iterdir()), [])

    def test_an_unchanged_interrupted_install_can_still_be_sealed(self):
        s = self.session
        s.installed = True
        s.outcome['phases'].append(dict(name='native-install-candidate', status='FAIL'))
        self.finish(lost=False)
        self.assertIn('seal-owned-resources', s.coordinator.completed)
        self.assertTrue(s.load()['mcpRuntimeSealed'])

    def test_a_failed_setup_pins_only_the_partial_unit_seal_it_actually_wrote(self):
        s = self.session
        s.installed = True
        s.outcome['phases'].append(dict(name='native-install-candidate', status='FAIL'))
        runtime = Path(s.load()['configPath']).parent / 'accept'
        runtime.mkdir(mode=0o700)
        (runtime / 'env').write_text('private-sentinel')
        template = fixture.UNIT / 'devbox-accept@.socket'
        template.write_bytes(driver.wsl_owned.SETUP_MARKER +
                             b'[Unit]\nDescription=devbox daemon socket (%i)\n\n[Socket]\n'
                             b'ListenStream=%t/devbox-%i.sock\nSocketMode=0600\n\n[Install]\nWantedBy=sockets.target\n')
        template.chmod(0o600)
        s.seal_before_cleanup()
        self.assertIn('sealFailure', s.outcome)
        self.assertNotIn('seal-owned-resources', s.coordinator.completed)
        partial = s.load()
        self.assertTrue(partial['mcpInterruptedSetup'])
        self.assertIsNone(partial['mcpRuntimeIdentity'])
        row, = (item for item in partial['sealedPaths'] if item['path'] == str(template))
        self.assertEqual(row['setupIdentity'][1], template.stat().st_ino)
        row['setupIdentity'][1] += 1
        dump(s.ownership, partial)
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), partial)
        self.assertTrue(template.exists())

    def test_phase_update_cannot_replace_a_link_or_restore_lost_ownership(self):
        s = self.session
        kept = s.ownership.rename(s.evidence / 'kept.json')
        s.ownership.symlink_to(kept)
        with self.assertRaises(ValueError):
            s.set_phase('candidate')
        self.assertEqual(s.ownership.readlink(), kept)
        self.assertIsNone(json.loads(kept.read_text())['phase'])
        s.ownership.unlink()
        kept.rename(s.ownership)
        self.finish(lost=True)

    def test_a_link_rejected_before_registration_cannot_reenter_normal_teardown(self):
        self.candidate()
        s = self.session
        kept = s.ownership.rename(s.evidence / 'kept.json')
        s.ownership.symlink_to(kept)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.rpc.assert_not_called()
        s.native.assert_not_called()
        self.finish(lost=True)
        self.assertEqual(s.ownership.readlink(), kept)

    def changed_identity(self, field, name=None):
        self.candidate()
        s = self.session
        changed = s.load()
        row = changed[field][name] if name else changed[field]
        row[1] += 1
        dump(s.ownership, changed)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.native.assert_not_called()
        self.finish(lost=True)
        self.assertEqual(json.loads(s.ownership.read_text()), changed)

    def test_changed_socket_identity_is_retained_before_registration(self):
        self.changed_identity('agentSocketIdentity')

    def test_changed_input_identity_is_retained_before_registration(self):
        self.changed_identity('mcpInputIdentity', 'P-TOOLS')

    def test_changed_profile_identity_is_retained_before_registration(self):
        self.changed_identity('mcpProfileIdentity', 'config.toml')

    def test_normal_phase_seal_registration_and_teardown_remain_available(self):
        self.candidate()
        s = self.session
        probe.run(s)
        s.native.assert_called_once()
        self.assertEqual(s.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        self.finish(lost=False)

    def test_missing_probe_approval_leaves_ordinary_owned_cleanup_available(self):
        self.candidate()
        s = self.session
        s.answers = dict(Q0=False)
        with self.assertRaises(ValueError):
            probe.run(s)
        s.native.assert_not_called()
        self.finish(lost=False)

    def test_a_change_of_selected_cases_does_not_abandon_the_original_stage(self):
        self.candidate()
        s = self.session
        s.cases.remove('MCPAPP')
        with self.assertRaises(ValueError):
            probe.run(s)
        s.native.assert_not_called()
        self.finish(lost=False)
