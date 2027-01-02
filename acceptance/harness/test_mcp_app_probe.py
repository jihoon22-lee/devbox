"""Offline MCP Apps acceptance. The installer, app, sockets and RPC are all stand-ins."""
from contextlib import ExitStack
import copy
import json
from pathlib import Path
import re
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import fixture
import mcp_app_probe as probe
import view_fixture
from common import dump, update_manifest
from test_s7_support import C_SHA, WORKTREE

CASES = ['A1', 'A2', 'MCPAPP', 'A6', 'A7', 'M4']
PROJECT = '1' * 32
AGENT = 'a' + '2' * 32
STEPS = ('connected', 'result', 'isolated', 'resource', 'draftDenied', 'callDenied', 'returned',
         'approved', 'confirmed', 'closed', 'chat', 'draftAdded', 'draftOnly', 'disconnected', 'cleanup')
FIRST_PHASES = ('prepare', 'select-tool', 'open-view', 'read-resource', 'propose-draft', 'request-call',
                'return-result', 'open-view', 'wait-confirmation', 'return-result', 'agents', 'tools',
                'return-result', 'verify-disconnect', 'cleanup')
DIGEST = 'be891c61a02148baf1f93050d40bca60e8be4c4b1412dc538a22c92e169e3608'
EXERCISE = ('read', 'draft-1', 'call-1', 'call-2', 'draft-3')


def native(step=None, reason='script'):
    until = STEPS.index(step) if step else len(STEPS)
    row = dict(appPid=31, checks={key: i < until for i, key in enumerate(STEPS)})
    if step:
        row.update(failure=dict(step=step, phase=FIRST_PHASES[until], reason=reason))
    return row


class Evidence(unittest.TestCase):
    def test_native_phases_and_post_action_checks_match_the_evidence_allowlist(self):
        root = Path(__file__).parent
        native_script = (root / 'native-mcp-app.ps1').read_text(encoding='ascii')
        steps = (root / 'mcp-steps.ps1').read_text(encoding='ascii')
        owner = (root / 'mcp-owner.ps1').read_text(encoding='ascii')
        self.assertIn("$McpProgress=@{Phase='prepare'}", native_script)
        self.assertIn('failure=@{step=$next;phase=$McpProgress.Phase;reason=$reason}', native_script)
        phases = {'prepare'}
        for script in (native_script, owner, steps):
            phase = None
            for line in script.splitlines():
                mark = re.fullmatch(r"\s*\$McpProgress\.Phase='([a-z-]+)'", line)
                if mark:
                    phase = mark[1]
                    phases.add(phase)
                if line.lstrip().startswith(('Invoke-McpControl ', 'Set-McpField ', 'Select-McpItem ', 'Select-McpCombo ',
                                              'Release-McpRequest ')):
                    self.assertIsNotNone(phase)
                    phases.add(phase + '-after')
        self.assertEqual(tuple(probe.PHASES), STEPS)
        self.assertEqual(set.union(*probe.PHASES.values()), phases)

    def test_failed_phase_is_required_and_must_belong_to_the_first_unfinished_step(self):
        row = native('connected', 'desktop-input')
        failure = dict(step='connected', reason='desktop-input')
        for phase in ('initial-idle', 'settle', 'uia', 'tools', 'tools-after', 'command', 'arguments',
                      'arguments-after', 'folder', 'connect', 'approve-command', 'wait-tool'):
            self.assertTrue(probe.valid_evidence(dict(row, failure=dict(failure, phase=phase)), 31), phase)
        for bad in (failure, dict(failure, phase='select-tool'), dict(failure, phase='private-sentinel'),
                    dict(failure, phase=['uia']), dict(failure, phase='uia', tick=42),
                    dict(failure, phase='initial-idle-after'), dict(failure, phase='command-after-after')):
            self.assertFalse(probe.valid_evidence(dict(row, failure=bad), 31))
        next_row = native('result', 'desktop-input')
        next_row['failure']['phase'] = 'select-tool'
        self.assertTrue(probe.valid_evidence(next_row, 31))
        self.assertFalse(probe.valid_evidence(dict(native(), phase='uia'), 31))

    def test_requires_a_strict_prefix_and_never_allows_extra_fields(self):
        full = native()
        partial = native('confirmed', 'approval')
        self.assertTrue(probe.valid_evidence(full, 31))
        for step in STEPS:
            self.assertTrue(probe.valid_evidence(native(step), 31))
        for bad in (
            None, dict(full, appPid=True), dict(full, appPid=31.0), dict(full, appPid=32),
            dict(full, port=0), dict(full, failure=partial['failure']),
            dict(full, checks=dict(full['checks'], chat=1)), dict(full, checks={}),
            dict(partial, checks=dict(partial['checks'], cleanup=True)),
            dict(partial, failure=dict(partial['failure'], step='closed')),
            dict(partial, failure=dict(partial['failure'], reason=['script'])),
            dict(partial, failure=dict(partial['failure'], reason='unknown')),
            dict(partial, failure=dict(partial['failure'], title='unsafe')),
        ):
            self.assertFalse(probe.valid_evidence(bad, 31))


class ProbeFixture(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        base = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        self.evidence = base / 'runs' / 'test'
        (self.evidence / 'cases').mkdir(parents=True)
        unit = base / '.config/systemd/user'
        unit.mkdir(parents=True)
        for key, value in dict(HOME=base, UNIT=unit, AGENT_SOCKETS=base / 'sockets', FIXTURE_PARENT=base).items():
            stack.enter_context(patch.object(fixture, key, value))
        for key, value in dict(require_lock=None, inspect_accept_absent={}, absent_parents=[],
                               runs_dir=base / 'runs', accept_paths=[]).items():
            stack.enter_context(patch.object(fixture, key, return_value=value))
        stack.enter_context(patch.object(probe, 'require_lock'))
        self.source = Path(WORKTREE) / 'crates/api/tests/support/mcp_window.py'
        self.git = stack.enter_context(patch.object(view_fixture, 'git', return_value=self.source.read_bytes()))
        self.local = r'C:\Local'
        self.token = C_SHA[:8] + '-11111111'
        self.install = self.local + '\\DevboxAccept-s7-' + self.token
        proof = dict(channel='accept', acceptAbsent=True, sourceSha=C_SHA, installPath=self.install,
                     windowsRoot=r'C:\dev\devbox-s7-accept-' + self.token)
        self.linux = dict(source_sha=C_SHA, version='1.2.0', sha256='a' * 64)
        extra = dict(flow='fresh', answers=dict(Q0=True), mcpApps=True, mcpCases=CASES,
                     linuxArtifacts=dict(candidate=self.linux), phase='candidate', phaseSha=C_SHA, phaseVersion='1.2.0')
        # Stage never needs a user unit, repository or executable here.
        with patch.object(fixture, 'make_project', side_effect=AssertionError('unneeded project')):
            self.manifest = fixture.stage(C_SHA, self.evidence, 'windows', proof, extra=extra, worktree=WORKTREE)
        m = self.load()
        self.root = Path(m['fixtureRoot'])
        self.project = dict(id=PROJECT, path=str(self.root / 'P-TOOLS'))
        self.tool = self.root / 'P-TOOLS' / 'mcp_window.py'
        self.marker = self.tool.with_name('mcp-confirmed-once')
        self.sent = self.root / 'sent'
        self.projects, self.tasks = [], []
        self.task = dict(id=AGENT, mode='chat', profile='s7-chat', projectId=PROJECT, location='project',
                         workdir=self.project['path'], worktreePath=None, prompt='s7-instruction', state='waiting',
                         chat=dict(waiting=0, generation=1, process='on', unknown=False))
        self.launch = dict(pid=31, cdpPort=0, startedUtc='2027-01-02T00:00:00.1234567Z',
                           executable=self.install + '\\Devbox.exe', updateFixture='')
        dump(self.evidence / 'native-launch-candidate.json', self.launch)
        dump(self.evidence / 'sc2-candidate.json', dict(firstDataPainted=[dict(run='31', visible='true', elapsed_ms=50)]))
        dump(self.evidence / 'instance-proof-candidate.json',
             dict(status='PASS', phase='candidate', sourceSha=C_SHA, version='1.2.0',
                  runningBinaryPinned=True, binarySha256=self.linux['sha256'], instance='accept'))
        matrix = dict(cases={case: dict(status='PASS') for case in ('A1', 'A2')},
                      gates={gate: dict(status='PASS') for gate in ('native_identity','installer','fixture','trust_answer')})
        matrix['cases']['A2']['measurement'] = dict(instrumented=False)
        self.session = SimpleNamespace(
            evidence=self.evidence, ownership=self.manifest, flow_name='fresh', answers=dict(Q0=True),
            args=SimpleNamespace(candidate_sha=C_SHA, worktree=WORKTREE), cases=CASES[:],
            matrix=matrix, installed=True, launched=True, token=self.token, local=self.local,
            binding=dict(candidate=dict(sha=C_SHA, version='1.2.0'),baseline=None),
            load=self.load, rpc=Mock(side_effect=self.rpc), windows=str,
            native=Mock(side_effect=self.complete), case_result=Mock())

    def load(self):
        return json.loads(self.manifest.read_text())

    def rpc(self, method, params=None):
        if method == 'projects.list':
            return dict(items=self.projects[:])
        if method == 'agents.list':
            return dict(items=self.tasks[:])
        if method == 'runtime.runs':
            self.assertEqual(params, dict(projectId=PROJECT, limit=1))
            return dict(items=[])
        self.assertEqual(method, 'projects.add')
        self.assertEqual(params, dict(path=self.project['path']))
        self.assertEqual(self.projects, [])
        self.projects.append(self.project)
        update_manifest(self.manifest, lambda m: m.update(projectIds=[PROJECT],projectIdByName={'P-TOOLS': PROJECT}))
        return self.project

    def complete(self, *args, **kwargs):
        self.receipts()
        self.finished_chat()
        return native()

    def receipts(self, count=5):
        folder = self.evidence / 'mcp-exercise'
        for i, step in enumerate(EXERCISE[:count]):
            for kind in ('wait', 'go', 'seen'):
                target = folder / (step + '.' + kind)
                with target.open('x') as f:
                    target.chmod(0o644 if kind == 'go' else 0o600)
                    f.write('%032x' % (i+1))

    def finished_chat(self):
        self.tasks.append(self.task)
        self.marker.write_bytes(b'17')
        self.sent.write_bytes(b'I')


class Installed(ProbeFixture):
    def setUp(self):
        super().setUp()
        proof = self.evidence / 'instance-proof-candidate.json'
        self.proof = dict(json.loads(proof.read_text()), staged=fixture.verify_staged(self.load()))
        dump(proof, self.proof)
        update_manifest(self.manifest, lambda m: m.update(mcpRuntimeSealed=True, mcpRuntimeIdentity={}))

    def test_another_install_cannot_supply_the_setup_evidence(self):
        proof = self.evidence / 'instance-proof-candidate.json'
        original = self.proof['staged']
        for changes in (dict(vaultPath='/other'), dict(mcpRuntimeIdentity={'accept': [1, 2, 3]})):
            dump(proof, dict(self.proof, staged=dict(original, **changes)))
            with self.assertRaises(ValueError):
                probe._candidate(self.session)
        dump(proof, self.proof)
        update_manifest(self.manifest, lambda m: m.pop('mcpRuntimeSealed'))
        with self.assertRaises(ValueError):
            probe._candidate(self.session)
        self.assertFalse(self.projects)

    def test_a_restarted_chat_does_not_authorize_disposal_of_its_socket(self):
        import socket
        m = dict(self.load(), agentIds=[AGENT], chatGeneration=2)
        path = fixture.AGENT_SOCKETS / (AGENT[1:13] + '-2.sock')
        with socket.socket(socket.AF_UNIX) as stream:
            stream.bind(str(path))
            with self.assertRaises(ValueError):
                fixture.remove_agent_sockets(m)
            self.assertTrue(path.is_socket())

    def test_resume_root_cleanup_after_socket_and_configuration_were_removed(self):
        m = self.load()
        proof = fixture.mcp_cleanup_proof(m)
        self.assertIsNotNone(proof)
        fixture.remove_agent_sockets(m)
        self.assertEqual(fixture.mcp_cleanup_proof(m), proof)
        config = Path(m['configPath']).parent
        config.rename(config.with_name('settled'))
        self.assertEqual(fixture.mcp_cleanup_proof(m), proof)
        (self.root / 'new-note').write_text('do not remove')
        self.assertIsNone(fixture.mcp_cleanup_proof(m))
        with self.assertRaises(ValueError):
            view_fixture.remove_mcp_root(m, fixture.MARKER, proof)
        self.assertTrue(self.tool.is_file())

    def test_only_the_approved_fresh_fixture_can_claim_the_profile_and_host_folder(self):
        m = self.load()
        self.assertNotIn('pfCase', m)
        self.assertEqual(set(m['projectPaths']), {'P-TOOLS'})
        self.assertEqual(m['mcpWindowFile'], dict(path=str(self.tool),mode=0o600,sha256=DIGEST))
        self.assertEqual(self.tool.read_bytes(), self.source.read_bytes())
        self.assertEqual(m['viewFiles'],view_fixture.pins(self.root,m['vaultPath'],'chatView'))
        self.assertNotIn('common', (self.root / 'synthetic').read_text())
        self.git.assert_called_with(WORKTREE, 'show', C_SHA+':crates/api/tests/support/mcp_window.py')
        for changes in (dict(mcpApps=1), dict(mcpApps=False), dict(mcpCases=CASES[:-1]), dict(pfCase='chatView'),
                        dict(draftProbe=True), dict(answers=dict(Q0=1)), dict(flow='upgrade'), dict(mode='wsl'),
                        dict(channel='prod'), dict(upgrade=True), dict(baselineSha=C_SHA),
                        dict(configPath='/foreign'), dict(socketPath='/foreign'),
                        dict(configText=m['configText'].replace('/synthetic','/unexpected')),
                        dict(projectPaths={'P-TOOLS':'/foreign'}), dict(viewFiles={})):
            with self.assertRaises(ValueError):
                fixture.validate_plan(dict(m, **changes))
        for field in ('path','sha256','mode'):
            bad = copy.deepcopy(m)
            bad['mcpWindowFile'][field] = 'other'
            with self.assertRaises(ValueError):
                fixture.validate_plan(bad)
        ordinary = fixture.fixture_plan(C_SHA, m['token'], 'windows', m['windowsRoot'])
        for key in ('mcpWindowFile', 'mcpCases', 'viewFiles'):
            with self.assertRaises(ValueError):
                fixture.validate_plan(dict(ordinary, **{key:m[key]}))

    def test_changed_script_bytes_never_reach_native(self):
        for path in (self.tool, self.root / 'words.py', self.root / 'script.json', self.root / 'synthetic'):
            original = path.read_bytes()
            path.write_bytes(b'altered')
            with self.assertRaises(ValueError):
                probe.run(self.session)
            path.write_bytes(original)
        self.session.native.assert_not_called()

    def test_extra_files_and_replaced_project_never_reach_native(self):
        for path in (self.sent, self.marker, self.root / 'unknown', self.tool.parent / 'other',
                     Path(self.load()['vaultPath']) / 'unexpected', fixture.AGENT_SOCKETS / 'foreign'):
            path.write_bytes(b'17')
            with self.assertRaises(ValueError):
                probe.run(self.session)
            path.unlink()
        self.git.return_value = b'other candidate'
        with self.assertRaises(ValueError):
            probe.run(self.session)
        self.git.return_value = self.source.read_bytes()
        elsewhere = self.root.parent / 'foreign'
        self.tool.parent.rename(elsewhere)
        self.tool.parent.symlink_to(elsewhere)
        with self.assertRaises(ValueError):
            probe.run(self.session)
        self.session.native.assert_not_called()
        self.assertFalse(self.projects)

    def test_requires_a_real_uninstrumented_candidate_launch(self):
        for changes in (dict(pid=True),dict(pid=32),dict(cdpPort=1),dict(cdpPort=False),
                        dict(executable='foreign'),dict(updateFixture='other')):
            dump(self.evidence / 'native-launch-candidate.json',dict(self.launch,**changes))
            with self.assertRaises(ValueError):
                probe.run(self.session)
        dump(self.evidence / 'native-launch-candidate.json',self.launch)
        for key, bad in [('cases',CASES[1:]),('answers',dict(Q0=False)),('flow_name','upgrade'),('installed',False)]:
            with patch.object(self.session,key,bad), self.assertRaises(ValueError):
                probe.run(self.session)
        with patch.dict(self.session.matrix['cases']['A2']['measurement'], instrumented=True), self.assertRaises(ValueError):
            probe.run(self.session)
        update_manifest(self.manifest,lambda m:m.update(phaseSha='b'*40))
        with self.assertRaises(ValueError):
            probe.run(self.session)
        self.session.native.assert_not_called()

    def test_only_one_chat_and_the_exact_marker_can_pass(self):
        probe.run(self.session)
        self.session.native.assert_called_once_with('native-mcp-app.ps1', Ownership=str(self.manifest),timeout=300)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','PASS'))
        m = self.load()
        self.assertEqual((m['agentIds'],m['chatGeneration']),([AGENT],1))
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report['checks'],native()['checks'])
        self.assertEqual(report['instructions'],1)
        self.assertTrue(report['confirmedOnce'])
        self.assertEqual(report['releasedSignals'], list(EXERCISE))
        self.assertNotIn('issued', report)
        fixture.remove_agent_sockets(m)
        self.assertFalse(fixture.AGENT_SOCKETS.exists())

    def test_receipts_do_not_substitute_for_the_observed_call(self):
        def claims_all(*args, **kwargs):
            self.receipts()
            return native()
        self.session.native.side_effect = claims_all
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))

    def test_observed_checks_without_the_reviewed_prompts_cannot_pass(self):
        def skips_confirmation(*args, **kwargs):
            self.finished_chat()
            return native()
        self.session.native.side_effect = skips_confirmation
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))

    def test_preexisting_signal_directory_is_never_adopted(self):
        folder = self.evidence / 'mcp-exercise'
        folder.mkdir(mode=0o700)
        (folder / 'owner').write_text('stale')
        probe.run(self.session)
        self.session.native.assert_not_called()
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.assertEqual((folder / 'owner').read_text(), 'stale')

    def test_extra_signal_before_connected_is_an_error_even_on_idle_stop(self):
        def early(*args, **kwargs):
            self.receipts(1)
            return native('connected', 'desktop-input')
        self.session.native.side_effect = early
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))

    def test_a_released_signal_is_not_an_observed_application_request(self):
        def lost(*args, **kwargs):
            self.receipts(1)
            return native('resource', 'desktop-input')
        self.session.native.side_effect = lost
        probe.run(self.session)
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'NOT_RUN'))
        self.assertEqual(report['releasedSignals'], ['read'])
        self.assertNotIn('issued', report)
        self.assertFalse(report['checks']['resource'])
        self.assertEqual(self.session.mcp_profile_state, 'unverified')

    def test_the_second_call_cannot_be_released_while_the_view_is_still_opening(self):
        def before_open(*args, **kwargs):
            self.receipts(4)
            return native('approved', 'desktop-input')
        self.session.native.side_effect = before_open
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))

    def test_the_last_draft_requires_its_own_ready_browser(self):
        def before_ready(*args, **kwargs):
            self.complete()
            row = native('draftAdded', 'desktop-input')
            row['failure']['phase'] = 'check-browser'
            return row
        self.session.native.side_effect = before_ready
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))

    def final_wait(self, phase):
        def pending(*args, **kwargs):
            self.receipts(4)
            self.finished_chat()
            path = self.evidence / 'mcp-exercise' / 'draft-3.wait'
            with path.open('x') as f:
                path.chmod(0o600)
                f.write('5' * 32)
            row = native('draftAdded', 'desktop-input')
            row['failure']['phase'] = phase
            return row
        self.session.native.side_effect = pending
        probe.run(self.session)
        self.assertEqual(self.session.mcp_profile_state, 'unverified')
        return self.session.case_result.call_args.args[:2]

    def test_last_wait_cannot_be_requested_before_reconnecting(self):
        self.assertEqual(self.final_wait('tools'), ('MCPAPP', 'FAIL'))

    def test_last_wait_can_start_before_the_last_browser_check(self):
        self.assertEqual(self.final_wait('check-browser'), ('MCPAPP', 'NOT_RUN'))
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report['releasedSignals'], list(EXERCISE[:4]))

    def test_never_turn_an_unavailable_step_into_a_pass(self):
        self.session.native.side_effect = lambda *a, **kw: native('isolated','desktop-input')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','NOT_RUN'))
        self.assertEqual(self.load()['agentIds'],[])

    def test_desktop_input_during_argument_entry_stops_once_with_a_fixed_phase(self):
        row = native('connected', 'desktop-input')
        row['failure']['phase'] = 'arguments'
        self.session.native.side_effect = lambda *a, **kw: row
        probe.run(self.session)
        self.session.native.assert_called_once()
        result = self.session.case_result.call_args.args
        self.assertEqual(result[:2], ('MCPAPP', 'NOT_RUN'))
        self.assertIn('arguments', result[3])
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report['failure'], row['failure'])
        self.assertEqual(self.session.mcp_profile_state, 'not-opened')

    def test_marker_before_the_confirmed_label_keeps_only_the_failure_diagnostic(self):
        row = native('confirmed', 'desktop-input')
        row['failure']['phase'] = 'wait-confirmation'
        def interrupted(*args, **kwargs):
            self.marker.write_bytes(b'17')
            return row
        self.session.native.side_effect = interrupted
        probe.run(self.session)
        self.session.native.assert_called_once()
        result = self.session.case_result.call_args.args
        self.assertEqual(result[:2], ('MCPAPP', 'FAIL'))
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report, dict(invalidEvidence=True, failure=row['failure']))
        self.assertEqual(self.session.mcp_profile_state, 'unverified')

    def test_sent_before_the_permission_card_keeps_the_chat_for_cleanup_but_fails(self):
        row = native('chat', 'desktop-input')
        row['failure']['phase'] = 'wait-chat-card'
        def interrupted(*args, **kwargs):
            self.complete()
            return row
        self.session.native.side_effect = interrupted
        probe.run(self.session)
        self.session.native.assert_called_once()
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.assertEqual(self.load()['agentIds'], [AGENT])
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report, dict(invalidEvidence=True, failure=row['failure']))
        self.assertEqual(self.session.mcp_profile_state, 'unverified')

    def test_invalid_phase_cannot_reach_the_diagnostic_or_prove_no_view_opened(self):
        row = native('connected', 'desktop-input')
        row['failure']['phase'] = 'private-sentinel'
        self.session.native.side_effect = lambda *args, **kwargs: row
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('MCPAPP', 'FAIL'))
        self.assertNotIn('private-sentinel', str(self.session.case_result.call_args))
        report = json.loads((self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertEqual(report, dict(invalidEvidence=True))
        self.assertEqual(self.session.mcp_profile_state, 'unverified')

    def test_malformed_output_has_no_raw_native_text_in_the_result(self):
        self.session.native.side_effect = lambda *a, **kw: dict(native(),title='private-sentinel')
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','FAIL'))
        self.assertNotIn('private-sentinel',(self.evidence / 'cases/MCPAPP.json').read_text())
        self.assertNotIn('private-sentinel',str(self.session.case_result.call_args))

    def test_transport_failure_after_start_still_records_the_right_chat(self):
        def fail(*a,**kw):
            self.tasks.append(self.task)
            raise RuntimeError('private-sentinel')
        self.session.native.side_effect = fail
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','FAIL'))
        self.assertEqual(self.load()['agentIds'],[AGENT])
        self.assertNotIn('private-sentinel',(self.evidence / 'cases/MCPAPP.json').read_text())

    def test_extra_send_invalidates_native_success_but_leaves_cleanup_ownership(self):
        def extra(*a,**kw):
            result = self.complete()
            self.sent.write_bytes(b'II')
            return result
        self.session.native.side_effect = extra
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','FAIL'))
        self.assertEqual(self.load()['agentIds'],[AGENT])

    def test_a_replaced_marker_is_not_followed(self):
        def changed(*a,**kw):
            result = self.complete()
            self.marker.unlink()
            self.marker.symlink_to(self.source)
            return result
        self.session.native.side_effect = changed
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','FAIL'))

    def test_preparing_chat_is_recorded_before_its_first_host_is_known(self):
        before = self.load()
        project = probe._register(self.session, before)
        self.tasks = [dict(self.task, state='preparing', chat=dict(generation=0, process='starting'))]
        record = probe.pf_windows.record_chat
        record(self.session, project, mcp_owner=before['token'])
        self.assertEqual(self.load()['agentIds'], [AGENT])
        self.assertIsNone(self.load().get('chatGeneration'))
        self.tasks = [self.task]
        record(self.session, project, mcp_owner=before['token'])
        self.assertEqual(self.load()['chatGeneration'], 1)
        self.tasks = [dict(self.task, id='a'+'3'*32)]
        with self.assertRaises(ValueError):
            record(self.session, project, mcp_owner=before['token'])
        self.assertEqual(self.load()['agentIds'], [AGENT])

    def test_a_foreign_task_cannot_enter_the_teardown(self):
        def foreign(*a,**kw):
            result = self.complete()
            self.task['profile']='other'
            return result
        self.session.native.side_effect = foreign
        probe.run(self.session)
        self.assertEqual(self.session.case_result.call_args.args[:2],('MCPAPP','FAIL'))
        self.assertEqual(self.load()['agentIds'],[])
