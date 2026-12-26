"""DRAFT uses only synthetic evidence and fake native processes here."""
import json
from pathlib import Path
import re
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import driver_support
from driver_windows import WindowsFlows
import evidence
import fixture
import validate
from test_s7_support import WORKTREE, matrix
from update_fixture import debug_port

CASES = 'A1,A2,DRAFT,A6,A7,M4'
RUN_TOKEN = 'aaaaaaaa-01234567'
OWNER_TOKEN = 'owned-0123456789ab'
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
        for paint in ([], [{'run': '31', 'elapsed_ms': 1200, 'visible': 'true'}]):
            with self.subTest(paint=paint):
                session = SimpleNamespace(cases=CASES.split(','), token=RUN_TOKEN, matrix={'gates': {}}, evidence=self.launch.parent,
                                          chains={'candidate': {'installerSha256': 'abc'}}, binding={'candidate': {'version': '1'}},
                                          install=Mock(return_value=({'bundledLinuxSha256': 'abc'}, {})), case_result=Mock(),
                                          launch_and_prove=Mock(return_value=({}, {'firstDataPainted': paint, 'startPhases': []})),
                                          run_case=Mock())
                WindowsFlows.fresh_flow(session, None, None)
                session.launch_and_prove.assert_called_once_with('candidate', CdpPort=debug_port(RUN_TOKEN))
                self.assertTrue(session.case_result.call_args.kwargs['measurement']['instrumented'])
                self.assertEqual([c.args[0] for c in session.run_case.call_args_list], ['DRAFT'] if paint else [])

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name) / RUN_TOKEN
        (root / 'cases').mkdir(parents=True)
        self.port = debug_port(RUN_TOKEN)
        self.launch = root / 'native-launch-candidate.json'
        self.record = dict(pid=31, cdpPort=self.port, updateFixture='')
        self.launch.write_text(json.dumps(self.record))
        self.trace = root / 'sc2-candidate.json'
        self.trace.write_text(json.dumps({'firstDataPainted': [{'run': '31', 'visible': 'true'}]}))
        self.session = SimpleNamespace(token=RUN_TOKEN, cases=CASES.split(','), flow_name='fresh', answers={'Q0': True},
                                       evidence=root, ownership=root / ('ownership-' + OWNER_TOKEN + '.json'), windows=str, case_result=Mock(),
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

    def test_only_fixed_failure_codes_at_the_first_incomplete_check_are_saved(self):
        for count, step, reason in [(0, 'pages', 'noPages'), (0, 'pages', 'singlePage'), (0, 'pages', 'extraPages'),
                                    (0, 'pages', 'mainSearch'), (0, 'pages', 'captureSearch'), (0, 'pages', 'origin'),
                                    (0, 'start', 'activation'), (0, 'empty', 'field'),
                                    (1, 'first', 'storage'), (2, 'reconfirmed', 'prompt'), (6, 'notePages', 'noteRoute'),
                                    (6, 'noteReady', 'timeout'), (8, 'shortcut', 'editor'), (10, 'noteStayed', 'listener')]:
            with self.subTest(step=step):
                checks = {name: index < count for index, name in enumerate(CHECKS)}
                row = dict(self.reply(), checks=checks, failure={'step': step, 'reason': reason})
                self.session.native.return_value = row
                self.assertEqual(self.probe(), ('DRAFT', 'FAIL'))
                self.assertEqual(json.loads(self.saved.read_text()), row)

    def test_rejects_forged_or_inconsistent_failure_details(self):
        failure = {'step': 'start', 'reason': 'activation'}
        stopped = dict(self.reply(), checks=dict.fromkeys(CHECKS, False), failure=failure)
        for row in [dict(self.reply(), failure=failure), dict(stopped, failure=None),
                    dict(stopped, checks=dict(stopped['checks'], prompt=True)),
                    *[dict(stopped, failure=dict(failure, **change)) for change in (
                        {'step': 'private'}, {'step': 'noteReady'}, {'reason': 'private'}, {'reason': 'activation\n'},
                        {'reason': ['activation']}, {'step': {}}, {'reason': True}, {'details': 'private'})]]:
            self.session.native.return_value = row
            self.assertEqual(self.probe(), ('DRAFT', 'FAIL'))
            self.assertEqual(json.loads(self.saved.read_text()), {'invalidEvidence': True})
            self.assertNotIn('private', str(self.session.case_result.call_args))

    def test_synthetic_webviews_classify_guards_without_forwarding_errors_or_input(self):
        subprocess.run(['node', evidence.BASE / 'test_draft_input.mjs', WORKTREE], check=True, timeout=15)

    def test_draft_port_uses_the_run_directory_not_the_fixture_owner(self):
        plan = fixture.fixture_plan('a' * 40, OWNER_TOKEN, 'windows', r'C:\dev\devbox-s7-accept-' + RUN_TOKEN,
                                    home=self.session.evidence)
        self.assertEqual(self.session.ownership.parent.name, self.session.token)
        self.assertEqual(self.session.ownership.name, 'ownership-' + plan['token'] + '.json')
        owner_port = debug_port(plan['token'])
        self.assertNotEqual(self.port, owner_port)
        self.launch.write_text(json.dumps(dict(self.record, cdpPort=owner_port)))
        with self.assertRaises(ValueError):
            self.probe()
        self.session.native.assert_not_called()
        # Check the native side of the same handoff without starting PowerShell.
        launch = (evidence.BASE / 'native-lifecycle.ps1').read_text(encoding='ascii').split("if ($Action -eq 'launch') {")[1]
        self.assertEqual(re.findall(r'ASCII\.GetBytes\(([^)]+)\)', launch), ['$runToken'])
        for guard in ('$runToken=Split-Path -Leaf (Split-Path -Parent $Ownership)', '$m.sourceSha.Substring(0,8)',
                      r"\A[0-9a-f]{8}-[0-9a-f]{8}\z", "'ownership-'+$m.token+'.json'",
                      r"$local+'\DevboxAccept-s7-'+$runToken", r"'C:\dev\devbox-s7-accept-'+$runToken",
                      '$native.windowsRoot', '$m.nativePreflight.windowsRoot'):
            self.assertIn(guard, launch.split('ASCII.GetBytes', 1)[0])

    def test_only_an_approved_fresh_capture_can_start_input_monitoring(self):
        launch = (evidence.BASE / 'native-lifecycle.ps1').read_text(encoding='ascii').split("if ($Action -eq 'launch') {")[1]
        before, _, after = launch.partition('Start-OwnedLoggedProcess -Executable $exe')
        for gate in ('review-approval-used.json', CASES, '$m.answers.Q0', '$m.phaseSha', '$native.sourceSha',
                     '$native.installedSelfCheck', '$native.channel', '$m.draftProbe', '$CdpPort -lt 39000',
                     '$CdpPort -gt 39899', '$env:DEVBOX_UPDATE_FIXTURE', '$native.processes', '$UpdateFixture',
                     '$m.sourceSha -cnotmatch', '--devbox-draft-probe=', 'Check-Owner $data', 'Check-Owner $roaming',
                     '$review.helperSha256.$helper', '$env:WEBVIEW2_USER_DATA_FOLDER', '$native.autoStarted'):
            self.assertIn(gate, before)
        self.assertIn('-Arguments $launchArgs', after.splitlines()[0])
        root = Path(WORKTREE) / 'app' / 'src-tauri' / 'src'
        app = (root / 'lib.rs').read_text()
        setup = app.split('.setup(|app|', 1)[1].split('main.build()?;', 1)[0]
        self.assertRegex(setup, r'#\[cfg\(devbox_update_fixture\)\]\s+platform::draft_input::register\(app.handle\(\)\)\?;')

        platform = root / 'platform'
        self.assertIn('#[cfg(devbox_update_fixture)]\npub mod draft_input;', (platform / 'mod.rs').read_text())
        registration = (platform / 'draft_input.rs').read_text()
        for gate in ('args.len() != 1', 'io.github.jihoon22lee.devbox.accept', 'DEVBOX_UPDATE_FIXTURE_SOURCE',
                     'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', 'WEBVIEW2_USER_DATA_FOLDER', 'std::process::id()',
                     'include_str!("draft_input.js")', '.js_init_script(js)'):
            self.assertIn(gate, registration)
        self.assertNotIn('invoke_handler', registration)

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
        script = (evidence.BASE / 'draft-steps.js').read_text()
        source += '\n' + script
        for check in (validate.scan_forbidden, validate.scan_user32, validate.scan_window_posts):
            self.assertEqual(check({'native-cdp.ps1': source}), [])
        self.assertIn("'draft'", source.splitlines()[1])
        for guard in ('review-approval-used.json', CASES, 'plugin:app|identifier', 'io.github.jihoon22lee.devbox.accept',
                      'metadata?.currentWindow?.label', 'location.origin', 'popout-capture-main', 'popout-note-' + b's7-draft.md'.hex(),
                      'capture_has_draft', 'devbox.capture.draft', 'plugin:event|emit_to', 'devbox://quit', 's7-draft.md',
                      'Digit6', '__s7DraftInput', 'verifyPeers', 'mainTools', 'noteStayed', 'Confirm-Listener'):
            self.assertIn(guard, source)
        for forbidden in ('quit_app', 'quit_prepared', 'quit_window_ready', 'notes.append', 'Input.dispatch',
                          'capture_open', 'SendKeys', 'Browser.close', 'sessionStorage.setItem', 'sessionStorage.removeItem'):
            self.assertNotIn(forbidden, source)
        draft = script.partition('} else if(capture){')[2]
        self.assertEqual(draft.count('.click()'), 2)  # previous confirmation once, then cancel
        self.assertEqual(draft.count('new KeyboardEvent('), 1)

    def test_native_diagnostic_codes_are_closed_and_include_transport_and_targets(self):
        import draft_probe
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        native = set(re.findall(r"\$failure\.reason='(\w+)'", source))
        self.assertTrue({'listener', 'pages', 'noPages', 'singlePage', 'extraPages', 'mainRoute', 'captureRoute',
                         'mainSearch', 'captureSearch', 'origin', 'targetIdentity', 'socketAddress',
                         'socketConnect', 'socketSend', 'socketReply', 'protocol', 'evaluation', 'invalidReply'} <= native)
        reasons = source.partition('$pageReasons=@(')[2].partition(')')[0]
        page = set(re.findall(r"'(\w+)'", reasons))
        self.assertEqual(native | page, draft_probe.REASONS)
        self.assertIn('[string]::Equals($answer,$code,[StringComparison]::Ordinal)', source)
        draft = source.partition('$draftScript=[Text.Encoding]')[2].partition('\n$pages=@(Read-Pages)')[0]
        for unsafe in ('$_.Exception', '$reply.', '$failure.reason=$answer', 'Write-', 'Out-File'):
            self.assertNotIn(unsafe, draft)

    def test_only_reviewed_pages_receive_each_step(self):
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        self.assertNotRegex(source, r'(?im)^\s*\$(home|host|pid|error)\s*=')  # read-only PowerShell variables
        steps = re.findall(r"Invoke-DraftStep \$(\w+)\[0\] '(\w+)'", source)
        self.assertEqual(steps, [('draftMain', 'start'), ('capture', 'empty'), ('capture', 'first'),
                                 ('draftMain', 'prompt'), ('capture', 'replace'), ('draftMain', 'reconfirmed'),
                                 ('capture', 'preserved'), ('draftMain', 'cancelled'), ('capture', 'clear'),
                                 ('draftMain', 'cleared'), ('draftMain', 'noteOpened'),
                                 ('note', 'notePages'), ('draftMain', 'notePeers'), ('note', 'noteReady'),
                                 ('draftMain', 'mainAgents'), ('note', 'shortcut'), ('draftMain', 'mainTools'), ('note', 'noteStayed')])
        self.assertEqual(set(re.findall(r'; \$checks\.(\w+)=\$true$', source, re.M)), set(CHECKS))

    @unittest.skipUnless(Path(validate.PS).is_file(), 'Windows PowerShell interop required')
    def test_note_document_poll_with_fake_pages_and_clock(self):
        from common import ps_command
        source = (evidence.BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        self.assertRegex(source, r'function Read-Pages \{\s+Confirm-Listener')
        self.assertRegex(source, r'function Invoke-Page\(\$page,\$expression\) \{\s+Confirm-Listener')
        # Run only the draft helpers and the notePages block. No native setup, network or WebView.
        helpers = source[source.index('function Limit-Wait'):source.index('function Await')]
        helpers += source[source.index('$pageReasons=@('):source.index('$checks=@{')]
        poll = source[source.index("$failure.step='notePages'"):source.index('$checks.noteOpened=$true')]
        poll = poll.replace('[Diagnostics.Stopwatch]::StartNew()', '$clock')
        script = r"""
$ErrorActionPreference='Stop'
$Port=39001
$draftOrigin='http://tauri.localhost'
$draftScript='fixed'
$draftBinding='test'
function Page($id,$path) {
  @{id=$id;url=$draftOrigin+$path;webSocketDebuggerUrl="ws://127.0.0.1:$Port/devtools/page/$id"}
}
$draftMain=@(Page 'm' '/agents')
$capture=@(Page 'c' '/popout/capture')
function Read-Pages {
  $log.lists++
  $m=$draftMain[0].Clone()
  $c=$capture[0].Clone()
  $n=Page 'n' '/popout/note/s7-draft.md'
  if ($case -eq 'absent' -or ($case -eq 'registration' -and $log.lists -eq 1)) { return $m,$c }
  if ($case -in @('blankChanged','blankInput','blankContent') -and $log.lists -eq 1) { $n.url='about:blank' }
  if ($log.lists -eq 2) {
    switch ($case) {
      registration { $n.url='about:blank' }
      blankChanged { $n=Page 'other' '/popout/note/s7-draft.md' }
      fakeBlank { $n.url='about:blank#other' }
      missingMain { return $c,$n }
      missingCapture { return $m,$n }
      extra { Page 'x' '/agents' }
      lost { return $m,$c }
      main { $m=Page 'other' '/agents' }
      capture { $c.url+='?changed' }
      note { $n=Page 'other' '/popout/note/s7-draft.md' }
      route { $n.url+='#other' }
      origin { $n.url='https://other.invalid/popout/note/s7-draft.md' }
      mainSocket { $m.webSocketDebuggerUrl+='x' }
      captureSocket { $c.webSocketDebuggerUrl+='x' }
      noteSocket { $n.webSocketDebuggerUrl+='x' }
    }
  }
  return $n,$m,$c
}
function Invoke-Page($page,$expression) {
  if ($expression -like 'fixed("noteReady",*') { $log.ready++; return 'checked' }
  if ($expression -like 'fixed("notePeers",*' -and $page.id -ceq 'm') {
    if ($case -eq 'peerInput') { return 'interrupted' }
    return 'checked'
  }
  if ($expression -notlike 'fixed("notePages",*' -or $page.id -cne 'n') { throw 'Unexpected read' }
  $log.reads++
  if ($page.url -ceq 'about:blank') {
    if ($case -eq 'blankInput') { return 'activation' }
    if ($case -eq 'blankContent') { return 'window' }
    return 'blank'
  }
  if ($case -eq 'registration') {
    if ($log.reads -eq 2) { return 'loading' }
    return 'checked'
  }
  if ($case -eq 'timeout') { return 'blank' }
  if ($case -eq 'late') { $clock.ElapsedMilliseconds=20000; return 'checked' }
  if ($log.reads -eq 1) { return 'blank' }
  if ($log.reads -eq 2) {
    if ($case -in @('interrupted','state','invalid')) { return $case }
    return 'loading'
  }
  if ($case -eq 'back') { return 'blank' }
  return 'checked'
}
function Start-Sleep($Milliseconds) {
  if ($Milliseconds -gt 150 -or $Milliseconds -le 0) { throw 'Unexpected wait' }
  $clock.ElapsedMilliseconds+=$Milliseconds
  if ($clock.ElapsedMilliseconds -gt 20150) { throw 'Unbounded wait' }
}
""" + helpers + r"""
function Scenario($case) {
  $failure=@{}
  $clock=@{ElapsedMilliseconds=0}
  $log=@{lists=0;reads=0;ready=0}
  try {
""" + poll + r"""
  } catch { $log.failed=$failure }
  $log.elapsed=$clock.ElapsedMilliseconds
  return $log
}
$results=@{}
foreach ($case in 'registration','absent','blankInput','blankContent','blankChanged','missingMain','missingCapture','fakeBlank',
                  'ok','extra','lost','main','capture','note','route','origin','mainSocket','captureSocket',
                  'noteSocket','timeout','late','back','interrupted','peerInput','state','invalid') {
  $results[$case]=Scenario $case
}
$results | ConvertTo-Json -Depth 4 -Compress
"""
        rows = ps_command(script, timeout=30)
        self.assertEqual(rows.pop('ok'), dict(lists=3, reads=3, ready=1, elapsed=300))
        self.assertEqual(rows.pop('registration'), dict(lists=4, reads=3, ready=1, elapsed=450))
        for case, row in rows.items():
            with self.subTest(case=case):
                self.assertEqual(row['ready'], 0)
                self.assertEqual(row['failed']['step'], 'notePages')
                if case == 'absent':
                    self.assertEqual((row['elapsed'], row['reads'], row['failed']['reason']), (20000, 0, 'timeout'))
                elif case == 'blankChanged':
                    self.assertEqual((row['lists'], row['reads'], row['failed']['reason']), (2, 1, 'targetIdentity'))
                elif case in ('blankInput', 'blankContent'):
                    reason = 'activation' if case == 'blankInput' else 'window'
                    self.assertEqual((row['lists'], row['reads'], row['failed']['reason']), (1, 1, reason))
                elif case in ('timeout', 'late'):
                    self.assertEqual(row['elapsed'], 20000)
                    self.assertEqual(row['failed']['reason'], 'timeout')
                elif case == 'peerInput':
                    self.assertEqual((row['lists'], row['elapsed'], row['failed']['reason']), (1, 0, 'interrupted'))
                elif case in ('interrupted', 'state', 'invalid', 'back'):
                    self.assertEqual(row['lists'], 3 if case == 'back' else 2)
                    if case in ('interrupted', 'state'):
                        self.assertEqual(row['failed']['reason'], case)
                else:
                    self.assertEqual((row['lists'], row['reads']), (2, 1))

    def test_main_still_on_agents_before_ctrl_6_reaches_the_focused_note_editor(self):
        source = (evidence.BASE / 'draft-steps.js').read_text()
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
