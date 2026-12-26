"""Dedicated performance cases, with no live app, service or helper process."""
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

import driver_support
import evidence
from driver_windows import WindowsFlows


def launch(index):
    return dict(pid=100 + index, startedUtc=str(index), cdpPort=0, executable='owned', updateFixture='')


def paint(record):
    return dict(firstDataPainted=[dict(run=str(record['pid']), visible='true', elapsed_ms=2181 + record['pid'] - 100)],
                startPhases=[])


class FirstView(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        (root / 'cases').mkdir()
        self.session = SimpleNamespace(cases=['A1', 'A2', 'firstView', 'A6', 'A7', 'M4'], evidence=root,
                                       flow_name='fresh', answers={'Q0': True}, args=SimpleNamespace(candidate_sha='a' * 40),
                                       case_result=Mock(), matrix={'gates': {}}, chains={'candidate': {'installerSha256': 'a'}},
                                       binding={'candidate': {'version': '1'}}, install=Mock(return_value=({'bundledLinuxSha256': 'a'}, {})),
                                       launch_and_prove=Mock(return_value=({}, paint(launch(0)))), run_case=Mock(side_effect=lambda _, fn: fn()))
        (root / 'native-launch-candidate.json').write_text(json.dumps(launch(0)))
        self.win = Mock(launch=Mock(side_effect=[launch(i) for i in range(1, 21)]), sc2=Mock(side_effect=paint))
        self.win.stop_owned.side_effect = [dict(stopped=True, pids=[100 + i]) for i in range(20)]
        self.win.assert_stopped = Mock(return_value={'stopped': True})

    def run_flow(self):
        with patch('pf_windows.require_lock'), patch('driver_windows.NativeOps', return_value=self.win):
            WindowsFlows.fresh_flow(self.session, None, None)

    def test_each_stop_and_launch_checks_the_original_desktop_input(self):
        import validate
        from common import ps_command
        ps = (evidence.BASE / 'native-lifecycle.ps1').read_text('ascii')
        stop = ps.split("if ($Action -eq 'stop-owned') {")[1].split("if ($Action -eq 'assert-stopped')")[0]
        start = ps.split("if ($Action -eq 'launch') {")[1].split("if ($Action -eq 'uninstall')")[0]
        for action, call in ((stop, 'Stop-Process -Id'), (start, 'Start-OwnedLoggedProcess -Executable')):
            self.assertIn('Test-ColdDesktop', action[:action.index(call)])
        if not Path(validate.PS).is_file():
            self.skipTest('Windows PowerShell interop required')
        guard = ps[ps.index('function Test-ColdDesktop'):].split('\n}', 1)[0] + '\n}'
        script = guard + r"""
function Read-ColdInput { $readings.Dequeue() }
function Cycle($ticks) {
    $m=@{pfCase='firstView'}
    $native=[pscustomobject]@{processes=@()}
    $readings=New-Object Collections.Queue
    foreach ($tick in $ticks) { $readings.Enqueue($tick) }
    $steps=@()
    foreach ($step in 'initial','stop','launch','stop','launch') {
        if (!(Test-ColdDesktop)) {break}
        $steps+=$step
        if ($step -eq 'initial') { $native.processes=@(@{stdout='owned'}) }
    }
    return ($steps -join ',')
}
@{busy=Cycle @(-1); paint=Cycle @(31,32); stopped=Cycle @(31,31,33);
  unknown=Cycle @(31,31,31,$null); quiet=Cycle @(31,31,31,31,31)} | ConvertTo-Json -Compress
"""
        self.assertEqual(ps_command(script), dict(busy='', paint='initial', stopped='initial,stop',
                                                  unknown='initial,stop,launch', quiet='initial,stop,launch,stop,launch'))

    def test_activity_refusal_sticks_through_teardown(self):
        from driver_windows import WindowsFlows
        session = WindowsFlows()
        session.cases = self.session.cases
        session.windows = str
        refusal = SimpleNamespace(stdout=json.dumps({'status': 'NOT_RUN', 'reason': 'desktop-input'}))
        with patch('driver_windows.command', return_value=refusal) as command:
            for action in ('stop-owned', 'launch', 'stop-owned'):
                with self.assertRaises(evidence.Unavailable):
                    session.native('native-lifecycle.ps1', Action=action)
            command.assert_called_once()
            command.return_value = SimpleNamespace(stdout='{"stopped":false}')
            self.assertFalse(session.native('native-lifecycle.ps1', Action='assert-stopped')['stopped'])

    def test_opt_in_only(self):
        cases = self.session.cases
        self.assertEqual(driver_support.selected_cases('fresh', ','.join(cases)), cases)
        for flow in evidence.FLOWS:
            self.assertNotIn('firstView', driver_support.selected_cases(flow))
            if flow != 'fresh':
                with self.assertRaises(ValueError):
                    driver_support.selected_cases(flow, ','.join(cases))
        with self.assertRaises(ValueError):
            driver_support.selected_cases('fresh', 'A1,A2,firstView')

    def test_a2_refuses_hidden_duplicate_and_unbound_paints_before_any_cycles(self):
        good = paint(launch(0))['firstDataPainted']
        for rows in ([dict(good[0], visible='false')], good * 2, [dict(good[0], run='101')]):
            with self.subTest(rows=rows):
                self.session.launch_and_prove.return_value = ({}, dict(firstDataPainted=rows, startPhases=[]))
                self.session.run_case = Mock()
                self.run_flow()
                self.assertEqual(self.session.case_result.call_args.args[:2], ('A2', 'FAIL'))
                self.session.run_case.assert_not_called()

    def test_first_install_is_separate_from_twenty_plain_relaunches(self):
        self.run_flow()
        self.session.launch_and_prove.assert_called_once_with('candidate')
        self.assertEqual(self.win.assert_stopped.call_count, 20)
        self.assertEqual(self.session.case_result.call_args.args[:2], ('firstView', 'PASS'))
        data = json.loads((self.session.evidence / 'cases/firstView.json').read_text())
        self.assertEqual(data['sha'], 'a' * 40)
        self.assertEqual(data['initial']['ms'], 2181)
        row = data['rows']['first-view']
        self.assertEqual(row['sets'], [dict(set=0, samples=[dict(index=i, ms=2182 + i) for i in range(20)])])
        self.assertEqual((row['p50'], row['p95']), (2191, 2200))
        self.assertEqual(row, data['rows']['sc2-first'])

    def test_invalid_samples(self):
        import pf_windows as pf
        self.win.sc2.side_effect = lambda row: paint(launch(30))
        with self.assertRaises(ValueError):
            self.run_flow()
        self.assertFalse((self.session.evidence / 'cases/firstView.json').exists())
        for change in [dict(visible='false'), dict(visible=True), dict(elapsed_ms=True), dict(elapsed_ms=-1)]:
            trace = paint(launch(1))
            trace['firstDataPainted'][0].update(change)
            with self.assertRaises(ValueError):
                pf.sample(launch(1), trace)
        for record in [dict(launch(1), cdpPort=39001), dict(launch(1), updateFixture='other')]:
            with self.assertRaises(ValueError):
                pf.sample(record, paint(record))
        for rows in ([], paint(launch(1))['firstDataPainted'] * 2):
            with self.assertRaises(ValueError):
                pf.sample(launch(1), dict(firstDataPainted=rows))

    def test_wrong_stop_or_repeated_launch_cannot_continue(self):
        self.win.stop_owned.side_effect = [dict(stopped=True, pids=[99])]
        with self.assertRaises(ValueError):
            self.run_flow()
        self.win.launch.assert_not_called()
        self.win.stop_owned.side_effect = [dict(stopped=True, pids=[100])]
        self.win.launch.side_effect = [launch(0)]
        with self.assertRaises(ValueError):
            self.run_flow()

    def test_over_budget_fails(self):
        def slow(record):
            row = paint(record)
            row['firstDataPainted'][0]['elapsed_ms'] += 1
            return row
        self.win.sc2.side_effect = slow
        self.run_flow()
        self.assertEqual(self.session.case_result.call_args.args[:2], ('firstView', 'FAIL'))


class Idle(unittest.TestCase):
    def test_only_dedicated_run_can_register_sixteen(self):
        import fixture
        cases = 'A1,A2,idle16,A6,A7,M4'
        self.assertEqual(driver_support.selected_cases('fresh', cases), cases.split(','))
        self.assertNotIn('idle16', driver_support.selected_cases('fresh'))
        with self.assertRaises(ValueError):
            driver_support.selected_cases('fresh', 'A1,A2,idle16')
        args = ('a' * 40, 'owned-0123456789ab', 'windows', r'C:\dev\devbox-s7-accept-test')
        normal = fixture.fixture_plan(*args)
        plan = fixture.fixture_plan(*args, pf_case='idle16')
        plan.update(flow='fresh', answers={'Q0': True})
        fixture.validate_plan(plan)
        self.assertEqual(len(plan['projectPaths']), 16)
        for change in (dict(flow='update'), dict(answers={'Q0': False}), dict(upgrade=True), dict(pfCase='other'),
                       dict(projectPaths=normal['projectPaths']), dict(projectPaths={**plan['projectPaths'], 'other': '/tmp'})):
            with self.assertRaises(ValueError):
                fixture.validate_plan({**plan, **change})

    def test_stat_start_time_and_pid_are_part_of_each_read(self):
        import pf_windows as pf
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / '31'
            folder.mkdir()
            # utime, stime, child ticks, starttime and rss in pages.
            fields = [0] * 22
            fields[11:15] = [51, 23, 10000, 20000]
            fields[19:] = [123, 0, 42]
            (folder / 'stat').write_text('31 (daemon (x)) ' + ' '.join(map(str, fields)))
            self.assertEqual(pf.read_process(Path(tmp), dict(pid=31, start=123), 4096), (74, 42 * 4096))
            with self.assertRaisesRegex(ValueError, 'changed'):
                pf.read_process(Path(tmp), dict(pid=31, start=124), 4096)

    def test_six_hundred_seconds_peak_and_one_core(self):
        import pf_windows as pf
        from test_s7_support import FakeClock
        clock = FakeClock()
        readings = iter((index // 2, 59000000 if index == 340 else 30000000) for index in range(601))
        check = Mock()
        report = pf.sample_idle(lambda: next(readings), check, 100, clock)
        self.assertEqual((report['cpuPercent'], report['peakBytes'], report['elapsed']), (0.5, 59000000, 600))
        self.assertEqual(len(report['samples']), 600)
        self.assertGreaterEqual(check.call_count, 600)
        with self.assertRaises(ValueError):
            pf.sample_idle(Mock(side_effect=[(4, 42), (3, 42)]), check, 100, clock)
        with self.assertRaises(ValueError):
            pf.sample_idle(lambda: (4, 42), lambda: clock.sleep(2), 100, clock)

    def test_rejects_activity_and_project_substitution(self):
        import pf_windows as pf
        def rpc(method, params=None):
            return {'items': replies[method]}
        replies = {'agents.list': [], 'projects.list': [{'id': 'i', 'path': '/owned'}], 'runtime.runs': []}
        pf.quiet_projects(rpc, {'i': '/owned'})
        for key in replies:
            with patch.dict(replies, {key: [{'id': 'other', 'path': '/owned'}]}), self.assertRaises(ValueError):
                pf.quiet_projects(rpc, {'i': '/owned'})

    def test_rejects_lost_or_visible_window(self):
        import pf_windows as pf
        hidden = dict(pid=31, visible=False)
        for state in (None, dict(event='expired'), dict(event='state', state=hidden, why='gone'),
                      dict(event='state', state=dict(hidden, visible=True)), dict(event='state', state=dict(hidden, pid=32))):
            with self.assertRaises(ValueError):
                pf.tray_state(state, 31)
