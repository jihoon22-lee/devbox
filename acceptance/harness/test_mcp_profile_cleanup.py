"""Exercise the real MCP probe and teardown decisions with no Windows or WSL processes."""
from contextlib import ExitStack
from copy import copy
import json
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import driver_cleanup
import fixture
import mcp_app_probe as probe
from common import dump, update_manifest
from test_mcp_app_probe import ProbeFixture, native


class ProfileCleanup(ProbeFixture):
    def setUp(self):
        super().setUp()
        proof = self.evidence / 'instance-proof-candidate.json'
        dump(proof, dict(json.loads(proof.read_text()), staged=fixture.verify_staged(self.load())))
        update_manifest(self.manifest, lambda m: m.update(
            mcpRuntimeSealed=True, mcpRuntimeIdentity={}, wslPreflight=dict(absentPaths=m['absentBefore']),
            nativePreflight=dict(m['nativePreflight'], appLocalData='owned-local', appRoamingData='owned-roaming')))
        dump(self.evidence / 'native-preflight.json', self.load()['nativePreflight'])
        dump(self.evidence / 'seal-owned-resources.json', dict(status='PASS', sealedPaths=self.load()['sealedPaths']))
        s = driver_cleanup.SessionCleanup()
        vars(s).update(vars(self.session))
        self.session = s
        s.rpc.side_effect = self.owned_rpc
        s.before = dict(wsl={'fixture': 'unchanged'}, windows=dict(processes=[], protocolCommand=None))
        s.outcome = dict(status='EXECUTED', phases=[])
        s.coordinator = SimpleNamespace(completed={'seal-owned-resources'})
        s.update_begun = False
        s.legacy_prefixes = []
        s.stage_dir = self.evidence / 'owned-stage'
        s.worktree_stat, s.start_tick = None, 0
        s.a7_result = Mock()
        self.actions = []
        self.attempt = self.evidence / 'mcp-app-attempt.json'

    def reply(self, owned, method, params):
        # Only the daemon is synthetic. Let rpc_owned authorize and persist
        # every reply, including projects.add and an empty agents.list.
        if method == 'projects.add':
            self.assertEqual(params, dict(path=self.project['path']))
            self.assertEqual(self.projects, [])
            self.projects.append(self.project)
            return self.project
        return self.rpc(method, params)

    def owned_rpc(self, method, params=None):
        return driver_cleanup.wsl_owned.rpc_owned(self.manifest, method, params, call=self.reply)

    def teardown_result(self, *, ownership_lost=False, lost_after_stop=False, fingerprint_error=False):
        s = self.session
        def lifecycle(script, **params):
            action = params['Action']
            self.actions.append(action)
            if lost_after_stop and action == 'stop-owned':
                update_manifest(self.manifest, lambda m: m.update(absentParentsBefore=['private-sentinel']))
            if fingerprint_error and action == 'fingerprint':
                raise RuntimeError('private-sentinel')
            return {
                'stop-owned': dict(stopped=True, pids=[31]),
                'assert-stopped': dict(stopped=True, checkedPids=[31], debugPortsClosed=[]),
                'uninstall': dict(status='PASS'),
                'fingerprint': s.before['windows'],
                'preflight': dict(acceptAbsent=True),
            }[action]
        s.native.side_effect = lifecycle
        guarded = []
        with ExitStack() as stack:
            for owner, method, answer in [
                (driver_cleanup.wsl_owned, 'cleanup', dict(status='PASS')),
                (driver_cleanup.wsl_owned, 'seal', {}),
                (driver_cleanup.wsl_owned, 'reseal', {}),
                (driver_cleanup.wsl_owned, 'fingerprint', s.before['wsl']),
                (driver_cleanup, 'worktree_orphans', dict(status='PASS')),
                (driver_cleanup, 'cleanup_stage', dict(status='PASS', removed=True)),
                (driver_cleanup, 'inspect_accept_absent', dict(acceptAbsent=True)),
                (driver_cleanup.foreign_files, 'plant', {}),
            ]:
                operation = stack.enter_context(patch.object(owner, method, return_value=answer))
                if method != 'fingerprint':
                    guarded.append(operation)
            stack.enter_context(patch('w1_windows.drvfs', return_value=self.evidence / 'owned-install'))
            s.teardown()
        if ownership_lost:
            self.assertEqual(self.actions, (['stop-owned'] if lost_after_stop else []) + ['fingerprint'])
            s.a7_result.assert_not_called()
            for operation in guarded:
                operation.assert_not_called()
        else:
            self.assertEqual(self.actions, ['stop-owned', 'assert-stopped', 'uninstall', 'fingerprint', 'preflight'])
        out = json.loads((self.evidence / 'driver-result.json').read_text())
        checks = {row['action']: row['status'] for row in out['cleanup']}
        required = ['prod-wsl-fingerprint']
        self.assertEqual(checks['prod-windows-fingerprint'], 'FAIL' if fingerprint_error else 'PASS')
        if not ownership_lost:
            required += ['wsl', 'windows', 'stage', 'wsl-worktree-orphans', 'accept-absent-after']
        for name in required:
            self.assertEqual(checks[name], 'PASS', name)
        self.assertEqual(out['prodComparison']['status'], 'NOT_PROVEN' if fingerprint_error else 'PASS')
        self.assertNotIn('private-sentinel', json.dumps(out))
        cases = {call.args[0]: call.args[1] for call in s.case_result.call_args_list}
        if ownership_lost:
            self.assertTrue(out['mcpOwnershipLost'])
            self.assertTrue(out['stageCleanup']['retained'])
            self.assertEqual((cases['A6'], cases['M4'], cases['A7'], out['status']), ('FAIL', 'FAIL', 'NOT_RUN', 'FAIL'))
            self.assertIn('MCP Apps installation and fixtures (ownership unconfirmed)', out['retainedResources'])
            self.assertIn('MCP Apps WebView2 temporary profiles and browsers (verification required)', out['retainedResources'])
            self.assertTrue(all(checks[k] == 'NOT_RUN' for k in ('native-stopped-precondition', 'wsl', 'windows', 'stage')))
            self.profile_result('FAIL', 'unverified')
        return out, cases

    def profile_result(self, status, proof):
        row = json.loads((self.evidence / 'teardown-mcp-app-profiles.json').read_text())
        self.assertEqual(row['status'], status)
        self.assertEqual(row['result'], dict(status=status, proof=proof))

    def needs_review(self):
        out, cases = self.teardown_result()
        self.assertEqual(cases['A6'], 'FAIL')
        self.assertEqual(cases['M4'], 'FAIL')
        self.assertEqual(out['status'], 'FAIL')
        self.assertRegex(' '.join(out['retainedResources']), r'(?i)MCP|WebView2')
        self.profile_result('FAIL', 'unverified')

    def test_input_after_open_before_ready_has_no_browser_or_profile_cleanup_proof(self):
        self.session.native.side_effect = lambda *a, **kw: native('isolated', 'desktop-input')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        self.needs_review()

    def test_helper_timeout_cannot_be_cleared_by_a_normal_uninstall(self):
        self.session.native.side_effect = TimeoutError('private-sentinel')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.needs_review()

    def test_lost_ownership_after_open_keeps_files_and_read_only_production_checks(self):
        def changed(*args, **kwargs):
            self.manifest.write_text('{"private-sentinel":')
            raise TimeoutError()
        self.session.native.side_effect = changed
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        out, cases = self.teardown_result(ownership_lost=True)
        self.assertEqual((cases['A6'], cases['M4'], out['status']), ('FAIL', 'FAIL', 'FAIL'))
        self.assertTrue(out['retainedResources'])
        self.profile_result('FAIL', 'unverified')
        self.assertEqual(self.manifest.read_text(), '{"private-sentinel":')

    def test_wrong_owner_fields_do_not_authorize_cleanup_even_after_verified_closure(self):
        probe.run(self.session)
        self.assertEqual(self.session.mcp_profile_state, 'verified-closed')
        original = self.load()
        admitted = self.session.mcp_owner
        for key, value in [
            ('nativePreflight', dict(original['nativePreflight'], installPath='private-sentinel')),
            ('mcpApps', False),
            ('mcpProfileIdentity', {}),
            ('mcpInputIdentity', {'P-TOOLS': [1, True]}),
            ('agentSocketIdentity', None),
            ('mcpProcesses', [{'pid': 31}]),
            ('chatGeneration', True),
            ('chatGeneration', None),
            ('absentBefore', ['private-sentinel']),
            ('wslPreflight', {}),
            ('sourceSha', 'd' * 40),
            ('sealedPaths', []),
        ]:
            with self.subTest(key=key):
                # A refusal is permanent for one run. Start each case from
                # the original probe's independent in-memory admission.
                self.session.mcp_owner = copy(admitted)
                self.session.outcome = dict(status='EXECUTED', phases=[])
                self.session.case_result.reset_mock()
                self.actions.clear()
                changed = dict(original, **{key: value})
                dump(self.manifest, changed)
                self.teardown_result(ownership_lost=True)
                self.assertEqual(self.load(), changed)

    def test_missing_owner_is_not_replaced_by_another_manifest(self):
        probe.run(self.session)
        self.session.ownership = None
        self.teardown_result(ownership_lost=True)
        self.assertIsNone(self.session.ownership)

    def test_teardown_cannot_adopt_a_preexisting_parent_or_changed_numeric_identities(self):
        # This empty parent was present before the candidate was admitted.
        # It can occur in parent_candidates() but was never absentParentsBefore.
        parent = fixture.UNIT / 'sockets.target.wants'
        parent.mkdir()
        paths = [parent / 'devbox-accept@accept.socket']
        fixture.accept_paths.return_value = paths
        update_manifest(self.manifest, lambda m: m.update(
            absentBefore=list(map(str, paths)), wslPreflight=dict(absentPaths=list(map(str, paths)))))
        self.assertIn(parent, fixture.parent_candidates())
        self.assertNotIn(str(parent), self.load()['absentParentsBefore'])
        probe.run(self.session)
        self.assertEqual(self.session.mcp_profile_state, 'verified-closed')
        original = self.manifest.read_text()
        admitted = self.session.mcp_owner
        for field, entry in [('absentParentsBefore', None), ('agentSocketIdentity', None),
                             ('mcpInputIdentity', 'P-TOOLS'), ('mcpProfileIdentity', 'config.toml')]:
            with self.subTest(field=field):
                self.session.mcp_owner = copy(admitted)
                self.session.outcome = dict(status='EXECUTED', phases=[])
                self.session.case_result.reset_mock()
                self.actions.clear()
                changed = json.loads(original)
                if field == 'absentParentsBefore':
                    changed[field].append(str(parent))
                else:
                    identity = changed[field][entry] if entry else changed[field]
                    identity[1] += 1  # Change only the inode, retaining valid structure and integer types.
                dump(self.manifest, changed)
                self.teardown_result(ownership_lost=True)
                self.assertEqual(self.load(), changed)
                self.assertEqual(list(parent.iterdir()), [])

    def test_failed_helper_cannot_rewrite_an_owner_link_by_observing_agents(self):
        kept = self.evidence / 'kept.json'
        observed = []

        def changed(*args, **kwargs):
            self.manifest.rename(kept)
            self.manifest.symlink_to(kept)
            raise TimeoutError('private-sentinel')

        def observe(method, params=None):
            if self.manifest.is_symlink():
                observed.append(method)
            return self.owned_rpc(method, params)

        self.session.rpc.side_effect = observe
        self.session.native.side_effect = changed
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.assertTrue(self.manifest.is_symlink())
        self.assertEqual(self.manifest.readlink(), kept)
        self.assertEqual(observed, [])
        self.teardown_result(ownership_lost=True)
        self.assertTrue(self.manifest.is_symlink())
        self.assertTrue(kept.is_file())

    def test_owner_replaced_during_agents_rpc_remains_a_link(self):
        kept = self.evidence / 'kept.json'
        reply = self.reply

        def replace_before_reply(owned, method, params):
            # quiet_projects also checks agents.list before and after registration.
            # Swap the owner only during the observer's first post-admission RPC.
            if method == 'agents.list' and self.attempt.is_file() and not kept.exists():
                self.manifest.rename(kept)
                self.manifest.symlink_to(kept)
            return reply(owned, method, params)

        self.reply = replace_before_reply
        probe.run(self.session)
        self.session.native.assert_called_once()
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.assertTrue(self.manifest.is_symlink())
        self.assertEqual(self.manifest.readlink(), kept)
        self.assertEqual(json.loads(kept.read_text())['agentIds'], [])
        self.teardown_result(ownership_lost=True)

    def test_restoring_the_record_after_a_refused_observation_does_not_authorize_cleanup(self):
        saved = []

        def changed(*args, **kwargs):
            saved.append(self.load())
            row = self.load()
            row['agentSocketIdentity'][1] += 1
            dump(self.manifest, row)
            raise TimeoutError('private-sentinel')

        self.session.native.side_effect = changed
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        dump(self.manifest, saved[0])
        self.teardown_result(ownership_lost=True)

    def test_owned_chat_terminal_metadata_does_not_stop_normal_teardown(self):
        self.task['terminalId'] = 'synthetic-terminal'
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'PASS'))
        probe.pf_windows.record_chat(self.session, self.project, mcp_owner=self.load()['token'])
        chat = self.load()['agents'][self.task['id']]
        self.assertEqual(chat, dict(terminalIds=['synthetic-terminal'], sessionIds=[]))
        out, cases = self.teardown_result()
        self.assertEqual((cases['A6'], cases['M4']), ('PASS', 'PASS'))
        self.assertFalse(out['retainedResources'])

    def test_link_in_place_of_owner_is_preserved(self):
        probe.run(self.session)
        kept = self.manifest.rename(self.evidence / 'kept.json')
        self.manifest.symlink_to(kept)
        self.teardown_result(ownership_lost=True)
        self.assertTrue(self.manifest.is_symlink())
        self.assertTrue(kept.is_file())

    def test_missing_seal_and_fingerprint_error_preserve_fixed_failure_evidence(self):
        probe.run(self.session)
        (self.evidence / 'seal-owned-resources.json').unlink()
        self.teardown_result(ownership_lost=True, fingerprint_error=True)
        self.assertNotIn('private-sentinel', (self.evidence / 'teardown-prod-windows-fingerprint.json').read_text())
        self.assertEqual(json.loads((self.evidence / 'prod-after.json').read_text())['wsl']['status'], 'PASS')

    def test_loss_after_stop_blocks_every_remaining_owned_action(self):
        probe.run(self.session)
        self.teardown_result(ownership_lost=True, lost_after_stop=True)
        self.assertEqual(self.load()['absentParentsBefore'], ['private-sentinel'])

    def test_interruption_inside_the_native_call_before_any_result_is_recorded(self):
        def interrupt(*args, **kwargs):
            self.assertEqual(json.loads(self.attempt.read_text()), dict(appPid=31, status='NOT_PROVEN'))
            raise KeyboardInterrupt()
        self.session.native.side_effect = interrupt
        with self.assertRaises(KeyboardInterrupt):
            probe.run(self.session)
        self.assertFalse((self.evidence / 'cases/MCPAPP.json').exists())
        self.needs_review()

    def test_existing_reservation_is_preserved_and_never_authorizes_a_second_attempt(self):
        self.attempt.write_text('private-sentinel')
        probe.run(self.session)
        self.session.native.assert_not_called()
        self.assertEqual(self.attempt.read_text(), 'private-sentinel')
        self.needs_review()
        self.assertEqual(self.attempt.read_text(), 'private-sentinel')

    def test_refused_preflight_never_reserves_an_attempt(self):
        self.session.answers = dict(Q0=False)
        with self.assertRaises(ValueError):
            probe.run(self.session)
        self.session.native.assert_not_called()
        self.assertFalse(self.attempt.exists())
        out, cases = self.teardown_result()
        self.assertEqual((cases['A6'], cases['M4']), ('PASS', 'PASS'))
        self.assertFalse(out['retainedResources'])
        self.assertFalse((self.evidence / 'teardown-mcp-app-profiles.json').exists())

    def test_a_clean_first_close_does_not_certify_the_second_opening(self):
        def second(*args, **kwargs):
            self.receipts(3)
            return native('approved', 'desktop-input')
        self.session.native.side_effect = second
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        self.needs_review()

    def test_disconnecting_the_first_session_does_not_certify_the_third_opening(self):
        def third(*args, **kwargs):
            self.receipts(4)
            self.finished_chat()
            return native('draftAdded', 'desktop-input')
        self.session.native.side_effect = third
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        self.needs_review()

    def test_disconnected_is_not_a_proof_of_profile_cleanup(self):
        def left(*args, **kwargs):
            self.complete()
            return native('cleanup', 'profile')
        self.session.native.side_effect = left
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.needs_review()

    def test_untrusted_helper_output_cannot_certify_cleanup(self):
        self.session.native.side_effect = lambda *a, **kw: dict(native(), title='private-sentinel')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.needs_review()

    def test_stopping_before_any_view_is_requested_does_not_invent_a_profile(self):
        self.session.native.side_effect = lambda *a, **kw: native('result', 'desktop-input')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        out, cases = self.teardown_result()
        self.assertEqual((cases['A6'], cases['M4']), ('PASS', 'PASS'))
        self.assertFalse(out['retainedResources'])
        self.profile_result('PASS', 'not-opened')

    def test_verified_disappearance_of_all_three_views_keeps_clean_teardown(self):
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'PASS'))
        out, cases = self.teardown_result()
        self.assertEqual((cases['A6'], cases['M4']), ('PASS', 'PASS'))
        self.assertFalse(out['retainedResources'])
        self.profile_result('PASS', 'verified-closed')

    def test_browser_is_recorded_on_the_owned_handle_and_rechecked_after_ready(self):
        steps = Path(__file__).with_name('mcp-steps.ps1').read_text(encoding='ascii')
        opening = steps.split('function Open-McpExample {', 1)[1].split('\n}', 1)[0]
        before, after = opening.split('Find-McpNode Text $McpNames.Ready $true')
        self.assertEqual(opening.count('Invoke-McpControl $McpNames.View'), 1)
        self.assertLess(before.index('Get-McpAppHandle $McpOwner'), before.index('Record-McpBrowser'))
        self.assertEqual(before.count('Wait-McpCondition'), 1)
        self.assertIn('if (!$opening.Recorded)', before)
        self.assertIn('$opening.Handle -ne $current', before)
        self.assertLess(after.index('Assert-McpViewIdentity $opening.Handle'), after.index('return $opening.Handle'))
        identity = steps.split('function Assert-McpViewIdentity(', 1)[1].split('\n}', 1)[0]
        self.assertLess(identity.index('Get-McpAppHandle $McpOwner'), identity.index('Get-McpBrowser'))
        self.assertGreater(identity.rindex('Get-McpAppHandle $McpOwner'), identity.index('Get-McpBrowser'))
        for key in ('Id', 'Started', 'Folder'):
            self.assertIn('$record.' + key, identity)
