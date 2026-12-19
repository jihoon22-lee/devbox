"""DRAFT uses only synthetic evidence and fake native processes here."""
import json
from pathlib import Path
import re
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import driver_support
from driver_windows import WindowsFlows
import evidence
import fixture
import validate
from test_s7_support import matrix
from update_fixture import debug_port

CASES = 'A1,A2,DRAFT,A6,A7,M4'
CHECKS = ('empty', 'prompt', 'reconfirmed', 'preserved', 'cancelled', 'cleared', 'noteOpened', 'mainAgents', 'shortcut', 'mainTools', 'noteStayed')


class DraftProbe(unittest.TestCase):
    def test_fresh_opt_in_only_with_full_cleanup_and_native_gates(self):
        for flow in evidence.FLOWS:
            self.assertNotIn('DRAFT', driver_support.selected_cases(flow))
            if flow != 'fresh':
                with self.assertRaises(ValueError):
                    driver_support.selected_cases(flow, CASES)
        for other in ('DRAFT', 'A1,A2,DRAFT', 'A1,A2,DRAFT,A7,M4', 'A1,A2,DRAFT,A6,M4',
                      'A1,A2,SC10,DRAFT,A6,A7,M4', 'A1,A2,A8,DRAFT,A6,A7,M4', CASES + ',M4'):
            with self.assertRaises(ValueError):
                driver_support.selected_cases('fresh', other)
        self.assertEqual(driver_support.selected_cases('fresh', CASES), CASES.split(','))
        self.assertIn('DRAFT', evidence.REQUIRES_NATIVE)
        self.assertIn('draft_probe', validate.NATIVE_MODULES)
        self.assertEqual(evidence.NEEDS['fresh']['DRAFT'], {'A1', 'A2'})
        report = matrix('fresh', Q0=True)
        for gate in ('installer', 'native_identity', 'fixture', 'trust_answer'):
            with self.assertRaises(ValueError):
                evidence.record(report, 'DRAFT', 'PASS', ['e'], surface='installed-native')
            report['gates'][gate] = {'status': 'PASS'}
        with self.assertRaises(ValueError):
            evidence.record(report, 'DRAFT', 'PASS', ['e'], surface='wsl-artifact')
        report['answers']['Q0'] = False
        with self.assertRaises(ValueError):
            evidence.record(report, 'DRAFT', 'PASS', ['e'], surface='installed-native')

    def test_separate_instrumented_launch_only_after_first_paint(self):
        for paint in ([], [{'run': '31'}]):
            with self.subTest(paint=paint):
                session = SimpleNamespace(cases=CASES.split(','), token='trial', matrix={'gates': {}},
                                          chains={'candidate': {'installerSha256': 'abc'}}, binding={'candidate': {'version': '1'}},
                                          install=Mock(return_value=({'bundledLinuxSha256': 'abc'}, {})), case_result=Mock(),
                                          launch_and_prove=Mock(return_value=({}, {'firstDataPainted': paint, 'startPhases': []})),
                                          run_case=Mock())
                WindowsFlows.fresh_flow(session, None, None)
                session.launch_and_prove.assert_called_once_with('candidate', CdpPort=debug_port('trial'))
                self.assertTrue(session.case_result.call_args.kwargs['measurement']['instrumented'])
                self.assertEqual([c.args[0] for c in session.run_case.call_args_list], ['DRAFT'] if paint else [])

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        (root / 'cases').mkdir()
        self.port = debug_port('trial')
        self.launch = root / 'native-launch-candidate.json'
        self.record = dict(pid=31, cdpPort=self.port, updateFixture='')
        self.launch.write_text(json.dumps(self.record))
        self.trace = root / 'sc2-candidate.json'
        self.trace.write_text(json.dumps({'firstDataPainted': [{'run': '31', 'visible': 'true'}]}))
        self.session = SimpleNamespace(token='trial', cases=CASES.split(','), flow_name='fresh', answers={'Q0': True},
                                       evidence=root, ownership=root / 'owned.json', windows=str, case_result=Mock(),
                                       native=Mock(return_value=self.reply()))
        self.saved = root / 'cases' / 'DRAFT.json'

    def reply(self):
        return {'appPid': 31, 'port': self.port, 'checks': dict.fromkeys(CHECKS, True)}

    def probe(self):
        import draft_probe
        with patch.object(draft_probe, 'require_lock') as lock:
            draft_probe.run(self.session)
            lock.assert_called_once()
        return self.session.case_result.call_args.args[:2]

    def test_records_only_bound_booleans(self):
        self.assertEqual(self.probe(), ('DRAFT', 'PASS'))
        self.session.native.assert_called_once_with('native-cdp.ps1', timeout=150, Action='draft', Port=self.port,
                                                    TimeoutMs=15000, Ownership=str(self.session.ownership))
        self.assertEqual(json.loads(self.saved.read_text()), self.reply())

    def test_invalid_evidence_and_unsafe_fields_never_pass_or_reach_disk(self):
        good = self.reply()
        for wrong in [None, dict(good, appPid=32), dict(good, port=self.port + 1), dict(good, text='private'),
                      dict(good, checks={}), dict(good, checks=dict(good['checks'], text='private')),
                      *[dict(good, checks=dict(good['checks'], **{k: False})) for k in CHECKS],
                      dict(good, checks=dict(good['checks'], reconfirmed=1)),
                      dict(good, checks=dict(good['checks'], preserved='private'))]:
            self.session.native.return_value = wrong
            self.assertEqual(self.probe(), ('DRAFT', 'FAIL'))
            self.assertNotIn('private', self.saved.read_text() + str(self.session.case_result.call_args))

    def test_update_launch_wrong_scope_never_reach_cdp(self):
        for change in ({'cdpPort': 0}, {'updateFixture': 'foreign'}):
            self.launch.write_text(json.dumps(dict(self.record, **change)))
            with self.assertRaises(ValueError):
                self.probe()
        self.launch.write_text(json.dumps(self.record))
        for change in ({'flow_name': 'update'}, {'cases': ['DRAFT']}, {'answers': {'Q0': False}}):
            with patch.dict(vars(self.session), change), self.assertRaises(ValueError):
                self.probe()
        self.session.native.assert_not_called()

    def test_draft_note_is_private_fixed_and_absent_in_other_runs(self):
        root = self.session.evidence
        with patch.object(fixture, 'fixture_root', return_value=root):
            plan = fixture.fixture_plan('a' * 40, 'owned-123456abcdef', 'windows', r'C:\dev\devbox-s7-accept-test', home=root)
            vault = Path(plan['vaultPath'])
            vault.mkdir(mode=0o700)
            Path(plan['configPath']).parent.mkdir(parents=True)
            for path, text in [(vault / plan['markerPath'], plan['markerText']), (Path(plan['configPath']), plan['configText']),
                               (Path(plan['configLocalPath']), plan['configLocalText'])]:
                path.write_text(text)
                path.chmod(0o600)
            fixture.verify_staged(plan)
            plan.update(draftProbe=True, answers={'Q0': True}, flow='fresh')
            with self.assertRaises((OSError, ValueError)):
                fixture.verify_staged(plan)
            note = vault / 's7-draft.md'
            note.write_text('s7-draft-fixture')
            note.chmod(0o600)
            fixture.verify_staged(plan)
            for other in ({'draftProbe': 'true'}, {'answers': {'Q0': False}}, {'flow': 'update'}, {'upgrade': True}):
                with self.assertRaises(ValueError):
                    fixture.verify_staged(dict(plan, **other))
            note.write_text('modified')
            with self.assertRaises(ValueError):
                fixture.verify_staged(plan)
            note.rename(vault / 'other')
            note.symlink_to(vault / 'other')
            with self.assertRaises(ValueError):
                fixture.verify_staged(plan)

    def test_transport_errors_cannot_leak_page_text(self):
        self.session.native.side_effect = RuntimeError('private')
        with self.assertRaisesRegex(RuntimeError, '^Draft probe transport failed$'):
            self.probe()

    def test_lock_and_same_visible_a2_process_required(self):
        import draft_probe
        with patch.object(draft_probe, 'require_lock', side_effect=RuntimeError('lock')), self.assertRaisesRegex(RuntimeError, 'lock'):
            draft_probe.run(self.session)
        for paint in ([], [{'run': '32', 'visible': 'true'}], [{'run': '31', 'visible': 'false'}]):
            self.trace.write_text(json.dumps({'firstDataPainted': paint}))
            with self.assertRaises(ValueError):
                self.probe()
        self.session.native.assert_not_called()

    def test_native_action_limits_and_fixed_sequence(self):
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        for check in (validate.scan_forbidden, validate.scan_user32, validate.scan_window_posts):
            self.assertEqual(check({'native-cdp.ps1': source}), [])
        self.assertIn("'draft'", source.splitlines()[1])
        for guard in ('review-approval-used.json', CASES, 'plugin:app|identifier', 'io.github.jihoon22lee.devbox.accept',
                      'metadata?.currentWindow?.label', 'location.origin', 'popout-capture-main', 'popout-note-' + b's7-draft.md'.hex(),
                      'capture_has_draft', 'devbox.capture.draft', 'plugin:event|emit_to', 'devbox://quit', 's7-draft.md',
                      'Digit6', 'isTrusted', 'userActivation', 'mainTools', 'noteStayed', 'Confirm-Listener'):
            self.assertIn(guard, source)
        for forbidden in ('quit_app', 'quit_prepared', 'quit_window_ready', 'notes.append', 'Input.dispatch',
                          'capture_open', 'SendKeys', 'Browser.close', 'sessionStorage.setItem', 'sessionStorage.removeItem'):
            self.assertNotIn(forbidden, source)
        self.assertEqual(source.count('.click()'), 2)  # previous confirmation once, then cancel
        self.assertEqual(source.count('new KeyboardEvent('), 1)

    def test_only_reviewed_pages_receive_each_step(self):
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        self.assertNotRegex(source, r'(?im)^\s*\$(home|host|pid|error)\s*=')  # read-only PowerShell variables
        steps = re.findall(r"^\s*Invoke-DraftStep \$(\w+)\[0\] '(\w+)'$", source, re.M)
        self.assertEqual(steps, [('draftMain', 'start'), ('capture', 'empty'), ('capture', 'first'),
                                 ('draftMain', 'prompt'), ('capture', 'replace'), ('draftMain', 'reconfirmed'),
                                 ('capture', 'preserved'), ('draftMain', 'cancelled'), ('capture', 'clear'),
                                 ('draftMain', 'cleared'), ('draftMain', 'noteOpened'), ('note', 'noteReady'),
                                 ('draftMain', 'mainAgents'), ('note', 'shortcut'), ('draftMain', 'mainTools'), ('note', 'noteStayed')])
        self.assertEqual(set(re.findall(r'^\s*\$checks\.(\w+)=\$true$', source, re.M)), set(CHECKS))

    def test_main_still_on_agents_before_ctrl_6_reaches_the_focused_note_editor(self):
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        main = source.partition('else if(step==="mainAgents"){')[2].partition('} else if')[0]
        self.assertIn('await revision(3)', main)
        self.assertIn('location.pathname==="/agents"', main)
        self.assertIn('!dialogs().length', main)
        self.assertIn(r'nav button[aria-label="\uc5d0\uc774\uc804\ud2b8"][aria-pressed="true"]', main)
        shortcut = source.partition('if(step==="shortcut"){')[2].partition('if(step==="noteStayed")')[0]
        focus = shortcut.index('s.editor.focus({preventScroll:true})')
        active = shortcut.index('document.activeElement===s.editor')
        self.assertLess(focus, active)
        self.assertLess(active, shortcut.index('s.editor.dispatchEvent(key)'))
        self.assertNotIn('window.dispatchEvent(key)', source)
