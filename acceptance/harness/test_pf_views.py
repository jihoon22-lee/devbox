"""The installed views have fixed inputs, target sets, profiles and evidence."""
import copy
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import tomllib
import unittest
from unittest.mock import Mock, patch

import driver_support
import evidence
import fixture
import owned_rpc
import pf_windows
import validate
from test_s7_support import BASE, C_SHA
from update_fixture import debug_port


def plan(case):
    m = fixture.fixture_plan(C_SHA, 'owned-123456abcdef', 'windows', r'C:\dev\devbox-s7-accept-test', pf_case=case)
    m.update(flow='fresh', answers={'Q0': True})
    return m


class Views(unittest.TestCase):
    def test_views_are_separate_and_pinned(self):
        for case in ('chatView', 'noteView', 'runView'):
            cases = ['A1', 'A2', case, 'A6', 'A7', 'M4']
            self.assertEqual(driver_support.selected_cases('fresh', ','.join(cases)), cases)
            self.assertIn(case, evidence.REQUIRES_NATIVE)
            for flow in evidence.FLOWS:
                self.assertNotIn(case, driver_support.selected_cases(flow))
                if flow != 'fresh':
                    with self.assertRaises(ValueError):
                        driver_support.selected_cases(flow, ','.join(cases))
            with self.assertRaises(ValueError):
                driver_support.selected_cases('fresh', 'A1,A2,' + case)
            m = plan(case)
            fixture.validate_plan(m)
            for change in (dict(flow='update'), dict(upgrade=True), dict(answers={'Q0': False}), dict(draftProbe=True)):
                with self.assertRaises(ValueError):
                    fixture.validate_plan({**m, **change})
        for name in ('native-lifecycle.ps1', 'native-cdp.ps1'):
            source = (BASE / name).read_text(encoding='ascii')
            for gate in ('chatView','noteView','runView','draft-steps.js', 'helperSha256', 'review-approval-used.json'):
                self.assertIn(gate, source)
        self.assertEqual(evidence.helper_hashes(BASE)['draft-steps.js'], evidence.sha256_file(BASE / 'draft-steps.js'))

    def test_pins_the_entire_chat_fixture_and_isolates_it(self):
        m = plan('chatView')
        profiles = tomllib.loads(m['configText'])['agents']['profiles']
        self.assertEqual([p['id'] for p in profiles], ['s7-shell', 's7-chat'])
        self.assertEqual(profiles[1]['hooks'], 'synthetic')
        self.assertEqual(set(m['viewFiles']), {'synthetic', 'words.py', 'script.json'})
        self.assertEqual(profiles[1]['command'], m['viewFiles']['synthetic']['path'] + ' --fixed')
        for key in m['viewFiles']:
            bad = copy.deepcopy(m)
            bad['viewFiles'][key]['mode'] ^= 0o100
            with self.assertRaises(ValueError):
                fixture.validate_plan(bad)
            for field in ('path', 'sha256'):
                bad = copy.deepcopy(m)
                bad['viewFiles'][key][field] += 'x'
                with self.assertRaises(ValueError):
                    fixture.validate_plan(bad)
        for change in (dict(pfCase='runView'), dict(vaultPath=m['fixtureRoot'] + '/other'),
                       dict(configText=m['configText'].replace('/synthetic', '/other'))):
            with self.assertRaises(ValueError):
                fixture.validate_plan({**m, **change})
        for other in ('runView', 'noteView', None):
            self.assertNotIn('s7-chat', plan(other)['configText'])

    def test_no_unreviewed_command_or_schedule(self):
        m = plan('runView')
        for params in pf_windows.run_definitions(m):
            owned_rpc.authorize(m, 'runtime.define', params)
            for change in [dict(command='other'), dict(cwd='/tmp'), dict(missed='runOnce')]:
                with self.assertRaises(ValueError):
                    owned_rpc.authorize(m, 'runtime.define', {**params, 'def': {**params['def'], **change}})
            with self.assertRaises(ValueError):
                owned_rpc.authorize(plan(None), 'runtime.define', params)

    def test_rejects_wrong_port_and_does_not_copy_page_data(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'cases').mkdir()
            token = 'aaaaaaaa-01234567'
            port = debug_port(token)
            m = plan('noteView')
            session = SimpleNamespace(flow_name='fresh', cases=['A1','A2','noteView','A6','A7','M4'], answers={'Q0': True},
                                      token=token, evidence=root, ownership='test', windows=str, load=lambda: m,
                                      native=Mock(), case_result=Mock())
            trace = dict(firstDataPainted=[dict(run='31', visible='true')])
            with patch('pf_windows.require_lock'), patch('fixture.verify_staged'):
                for actual in (port+1, port):
                    (root / 'native-launch-candidate.json').write_text(json.dumps(dict(pid=31, cdpPort=actual, updateFixture='')))
                    session.native.return_value = dict(appPid=31, port=port, checked=True, case='noteView', other='private')
                    with self.assertRaises(ValueError):
                        pf_windows.view(session, None, 'noteView', trace)
                self.assertEqual(session.native.call_count, 1)
                self.assertFalse(list((root / 'cases').iterdir()))

    @patch('pf_windows.require_lock')
    @patch('fixture.verify_staged')
    @patch('pf_windows.quiet_projects')
    @patch('pf_windows.tray_return')
    @patch('pf_windows.record_chat', return_value=dict(state='idle', chat=dict(waiting=1)))
    def test_guard_failures_keep_only_bound_codes(self, *_):
        token = 'aaaaaaaa-01234567'
        port = debug_port(token)
        trace = dict(firstDataPainted=[dict(run='31', visible='true')])
        for expected, step, reason in [
                ('chatView', 'chatStart', 'timeout'), ('chatView', 'chatReserve', 'interrupted'),
                ('chatView', 'chatEnd', 'state'), ('chatReturn', 'chatReturn', 'visibility'),
                ('noteView', 'pages', 'singlePage'), ('noteView', 'note125', 'editor'), ('runView', 'runView', 'route')]:
            with self.subTest(step=step), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / 'cases').mkdir()
                (root / 'native-launch-candidate.json').write_text(json.dumps(dict(pid=31, cdpPort=port, updateFixture='')))
                case = 'chatView' if expected == 'chatReturn' else expected
                session = SimpleNamespace(flow_name='fresh', cases=['A1','A2',case,'A6','A7','M4'], answers={'Q0': True},
                                          token=token, evidence=root, ownership='test', windows=str, load=lambda: plan(case),
                                          native=Mock(), case_result=Mock(), rpc=Mock(return_value=dict(id='p')))
                first = [dict(appPid=31, port=port, case=case, checked=True)] if expected != case else []
                codes = dict(step=step, reason=reason)
                row = dict(appPid=31, port=port, checked=False, case=expected, failure=codes)
                for bad in [None, dict(row, appPid=31.0), dict(row, port=port+1), dict(row, case='private'),
                            dict(row, checked=0), dict(row, extra='private'),
                            *[dict(row, failure=dict(codes, **change)) for change in (
                                dict(step='start'), dict(step='private'), dict(reason='private'), dict(reason=['timeout']),
                                dict(reason='timeout\n'), dict(extra='private'))]]:
                    session.native.side_effect = first + [bad]
                    with self.assertRaises(ValueError) as raised:
                        pf_windows.view(session, None, case, trace)
                    self.assertNotIn('private', str(raised.exception))
                    self.assertFalse(list((root / 'cases').iterdir()))
                    session.case_result.assert_not_called()
                session.native.side_effect = first + [row]
                with self.assertRaisesRegex(ValueError, f'{expected}.*{step}.*{reason}'):
                    pf_windows.view(session, None, case, trace)
                name = 'cases/' + case + '-error.json'
                self.assertEqual(json.loads((root / name).read_text())['failure'], codes)
                self.assertEqual(session.case_result.call_args.args[:3], (case, 'FAIL', [name]))
                self.assertEqual(session.case_result.call_args.kwargs['viewFailure'], codes)

    def test_staged_files_and_no_command_execution(self):
        import runpy
        import view_fixture
        with tempfile.TemporaryDirectory() as tmp, patch.object(fixture, 'fixture_root', return_value=Path(tmp)), \
                patch.object(fixture, 'AGENT_SOCKETS', Path(tmp) / 'sockets'):
            root = Path(tmp)
            m = fixture.fixture_plan(C_SHA, 'owned-123456abcdef', 'windows', r'C:\dev\devbox-s7-accept-test',
                                     home=root, pf_case='chatView')
            m.update(flow='fresh', answers={'Q0': True})
            fixture.create_agent_sockets(m)
            vault = Path(m['vaultPath'])
            vault.mkdir(mode=0o700)
            Path(m['configPath']).parent.mkdir(parents=True)
            files = {Path(m['configPath']): m['configText'], Path(m['configLocalPath']): m['configLocalText'],
                     vault / m['markerPath']: m['markerText']}
            files.update({root / k: v for k, v in view_fixture.files('chatView').items()})
            for path, body in files.items():
                path.write_text(body)
                path.chmod(0o700 if path == root / 'synthetic' else 0o600)
            fixture.verify_staged(m)
            tool = root / 'synthetic'
            self.assertTrue(tool.read_bytes().startswith(b'#!/usr/bin/python3 -IB\n'))
            tool.chmod(0o600)
            with self.assertRaises(ValueError):
                fixture.verify_staged(m)
            tool.chmod(0o700)
            respond = runpy.run_path(root / 'words.py')['respond']
            script = json.loads((root / 'script.json').read_text())
            send = lambda **cmd: list(respond({'command': cmd}, script, root))
            out = send(type='instruct', id='s7', content={'type':'text','text':'s7-instruction'})
            self.assertEqual([event['event']['type'] for event in out], ['accepted','turnStarted','item'])
            with self.assertRaises(ValueError):
                send(type='answer', request='s7-request', answer=dict(choice='allowOnce'))
            end = send(type='answer', request='s7-request', answer=dict(choice='refuse'))
            self.assertEqual([e['event']['type'] for e in end], ['requestClosed', *(['item'] * 6), 'turnEnded'])
            self.assertEqual((root / 'sent').read_bytes(), b'IR')
            with self.assertRaises(ValueError):
                send(type='instruct', id='x', content=dict(text='run: arbitrary'))
            for name in m['viewFiles']:
                file = root / name
                file.write_text('changed')
                with self.assertRaises(ValueError):
                    fixture.verify_staged(m)
                file.write_text(files[file])

    def test_only_our_chat_is_recorded_for_cleanup(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'owned.json'
            owned = plan('chatView')
            owned['projectIdByName'] = {'P-TOOLS': 'p'}
            path.write_text(json.dumps(owned))
            project = dict(id='p', path=owned['projectPaths']['P-TOOLS'])
            task = dict(id='a' + '1' * 32, profile='s7-chat', mode='chat', projectId='p', workdir=project['path'],
                        location='project', worktreePath=None, prompt='s7-instruction')
            session = SimpleNamespace(ownership=path, rpc=Mock())
            for change in [dict(id='other'), dict(profile='s7-shell'), dict(location='worktree'), dict(workdir='/foreign'),
                           dict(projectId='other'), dict(prompt='other')]:
                session.rpc.return_value = {'items': [{**task, **change}]}
                with self.assertRaises(ValueError):
                    pf_windows.record_chat(session, project)
                self.assertEqual(json.loads(path.read_text())['agentIds'], [])
            session.rpc.return_value = {'items': [task]}
            pf_windows.record_chat(session, project)
            self.assertEqual(json.loads(path.read_text())['agentIds'], [task['id']])

    @unittest.skipUnless(Path(validate.PS).is_file(), 'Windows PowerShell interop required')
    def test_page_replacement_stops_before_the_next_scale(self):
        from common import ps_command
        source = (BASE / 'native-cdp.ps1').read_text(encoding='ascii')
        helpers = source[source.index('$pageReasons=@('):source.index('$checks=@{')]
        body = source[source.index('  $checks=@{'):source.index("$failure.reason='mainRoute'\n    $draftMain")]
        body += source[source.index('  } catch {\n    # No more input'):source.index('  exit\n}\n$pages=')]
        script = r"""
$ErrorActionPreference='Stop'
$Port=39001
$owners=@(31)
$draftBinding='test'
$draftScript='fixed'
function Confirm-Listener {}
function Page($id,$path) {
  @{id=$id;url='http://tauri.localhost'+$path;webSocketDebuggerUrl="ws://127.0.0.1:$Port/devtools/page/$id"}
}
function Read-Pages {
  if ($case -eq 'single') {return Page 'm' '/agents'}
  if (!$log.steps.Count) {return (Page 'm' '/agents'),(Page 'c' '/popout/capture')}
  $m=Page 'm' '/notes'
  if ($view -eq 'chatView') {$m=Page 'm' '/agents'}
  if ($view -eq 'runView') {$m=Page 'm' '/runs'}
  $c=Page 'c' '/popout/capture'
  switch($case) {
    extra { Page 'x' '/agents' }
    path { $m.url+='#other' }
    replaced { $c=Page 'new' '/popout/capture' }
    socket { $c.webSocketDebuggerUrl+='x' }
    last { if ($log.steps.Count -eq 3) { $m=Page 'other' '/notes' } }
  }
  return $c,$m
}
function Invoke-Page($page,$expression) {
  if ($page.id -cne 'm') {throw 'wrong window'}
  $log.steps+=$expression.Split('"')[1]
  if ($case -in @('interrupted','returnInterrupted')) {return 'interrupted'}
  if ($case -eq 'returnOk') {return ('checked/'+$m.agentIds[0])}
  if ($case -eq 'returnWrong') {return ('checked/a'+'2'*32)}
  return 'checked'
}
""" + helpers + r"""
function Scenario($case) {
  $view=if ($case -like 'return*' -or $case -eq 'chat') {'chatView'} elseif ($case -eq 'run') {'runView'} else {'noteView'}
  $m=@{agentIds=@(('a'+'1'*32))}
  $native=@{processes=@()}
  if ($case -like 'return*') {$native.processes=@(@{purpose='second-launch'})}
  $log=@{steps=@()}
  $json=@(& {
""" + body + r"""
  })
  if ($json.Count -ne 1) {throw 'Expected one result'}
  $result=$json[0] | ConvertFrom-Json
  if ($result.appPid -ne 31 -or $result.port -ne $Port -or $result.checked -isnot [bool]) {throw 'Invalid result'}
  if ($result.checked) {$log.done=$true}
  else {$log.failed=$true; $log.failure=$result.failure; $log.view=$result.case}
  return $log
}
$rows=@{}
foreach($case in 'ok','single','extra','path','replaced','socket','last','interrupted','chat','run',
        'returnOk','returnWrong','returnInterrupted') { $rows[$case]=Scenario $case }
$rows | ConvertTo-Json -Depth 4 -Compress
"""
        rows = ps_command(script, timeout=30)
        steps = ['note100', 'note125', 'note150']
        self.assertEqual(rows.pop('ok'), dict(done=True, steps=steps))
        self.assertEqual(rows.pop('chat'), dict(done=True, steps=['chatStart','chatReserve','chatEnd']))
        self.assertEqual(rows.pop('run'), dict(done=True, steps=['runView']))
        self.assertEqual(rows.pop('returnOk'), dict(done=True, steps=['chatReturn']))
        for name, reason in [('returnWrong','targetIdentity'), ('returnInterrupted','interrupted')]:
            self.assertEqual(rows.pop(name), dict(failed=True, steps=['chatReturn'], view='chatReturn',
                                                  failure=dict(step='chatReturn', reason=reason)))
        self.assertEqual(rows.pop('single'), dict(failed=True, steps=[], view='noteView',
                                                  failure=dict(step='pages', reason='singlePage')))
        for name, row in rows.items():
            self.assertEqual(row['view'], 'noteView')
            self.assertTrue(row['failed'])
            self.assertEqual(row['steps'], steps if name == 'last' else steps[:1], name)

    def test_chat_counts_and_teardown_survive_the_handover(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'cases').mkdir()
            token = 'aaaaaaaa-01234567'
            port = debug_port(token)
            m = plan('chatView')
            m['fixtureRoot'] = str(root)
            project = dict(id='p', path=m['projectPaths']['P-TOOLS'])
            m['projectIdByName'] = {'P-TOOLS': 'p'}
            task = dict(id='a' + '1' * 32, profile='s7-chat', mode='chat', projectId='p', workdir=project['path'],
                        location='project', worktreePath=None, prompt='s7-instruction', state='idle', chat=dict(waiting=1, generation=3))
            session = SimpleNamespace(flow_name='fresh', cases=['A1','A2','chatView','A6','A7','M4'], answers={'Q0': True},
                                      token=token, evidence=root, ownership=root / 'owned.json', windows=str, load=lambda: m,
                                      native=Mock(), case_result=Mock(), rpc=Mock())
            trace = dict(firstDataPainted=[dict(run='31', visible='true')])
            (root / 'native-launch-candidate.json').write_text(json.dumps(dict(pid=31, cdpPort=port, updateFixture='')))
            with patch('pf_windows.require_lock'), patch('fixture.verify_staged'), patch('pf_windows.tray_return') as tray:
                for sent, after in ((b'IRI', task), (b'IR', dict(task, id='a'+'2'*32)),
                                    (b'IR', dict(task, chat=dict(waiting=0))), (b'IR', task)):
                    session.ownership.write_text(json.dumps(m))
                    (root / 'sent').write_bytes(sent)
                    session.rpc.side_effect = [dict(items=[]), dict(items=[]), project, dict(items=[project]),
                                               dict(items=[]), dict(items=[]), dict(items=[task]), dict(items=[after])]
                    session.native.side_effect = [dict(appPid=31, port=port, case=case, checked=True)
                                                  for case in ('chatView', 'chatReturn')]
                    if sent == b'IRI' or after != task:
                        with self.assertRaises(ValueError):
                            pf_windows.view(session, None, 'chatView', trace)
                        session.case_result.assert_not_called()
                    else:
                        pf_windows.view(session, None, 'chatView', trace)
                        self.assertEqual(session.case_result.call_args.args[:2], ('chatView', 'PASS'))
                    self.assertEqual(json.loads(session.ownership.read_text())['agentIds'], [task['id']])
                    self.assertEqual(json.loads(session.ownership.read_text())['chatGeneration'], 3)
                self.assertEqual(tray.call_count, 4)
