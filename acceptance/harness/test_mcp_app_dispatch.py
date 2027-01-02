"""Dispatch and evidence for MCP Apps, without a desktop or a fixture on disk."""
import json
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import driver
import driver_support
from driver_windows import WindowsFlows
import evidence as ev
from test_s7_support import matrix
import validate

CASES = ['A1', 'A2', 'MCPAPP', 'A6', 'A7', 'M4']
VISIBLE = {'run': '31', 'elapsed_ms': 500, 'visible': 'true'}


def session():
    return SimpleNamespace(
        cases=CASES.copy(), answers={'Q0': True}, flow_name='fresh', matrix={'gates': {}},
        args=SimpleNamespace(candidate_sha='a' * 40, worktree=Path('/candidate')),
        coordinator=SimpleNamespace(phase=lambda _, act: act()), sides={}, outcome={}, scripts={},
        evidence=Path('/fake-evidence'), root=Path('/fake-root'),
        binding={'candidate': {'version': '1.2.0'}},
        chains={'candidate': {'installerSha256': 'abc', 'linux': {}}},
        install=Mock(return_value=({'bundledLinuxSha256': 'abc'}, {})),
        launch_and_prove=Mock(return_value=({}, {'firstDataPainted': [VISIBLE], 'startPhases': []})),
        case_result=Mock(), run_case=Mock(side_effect=lambda _, act: act()),
    )


class McpAppDispatch(unittest.TestCase):
    def test_mcp_ui_helper_is_never_restarted_even_if_interop_reports_a_dropped_connection(self):
        s = session()
        s.windows = lambda path: 'C:\\fixture\\' + path.name
        s.mcp_stage, s.load = object(), Mock()
        lost = '<3>WSL (1234 - ) ERROR: UtilAcceptVsock:273: accept4 failed 110\n'
        success = subprocess.CompletedProcess([], 0, '{"ok":true}', '')
        for first in (subprocess.CompletedProcess([], 1, '', lost),
                      subprocess.CompletedProcess([], 1, '{"ok":true}', 'private message'),
                      subprocess.TimeoutExpired(['private command'], 3)):
            with self.subTest(first=type(first)), patch('common.record_bridge_repeat') as repeat, \
                    patch('common.time.sleep'), patch('driver_support.subprocess.run', side_effect=[first, success]) as run:
                with self.assertRaises(RuntimeError):
                    WindowsFlows.native(s, 'native-mcp-app.ps1', timeout=3, Ownership='fixture')
                run.assert_called_once()
                repeat.assert_not_called()
                self.assertEqual(run.call_args.kwargs['timeout'], 3)
        with patch('driver_support.subprocess.run', return_value=success) as run:
            self.assertEqual(WindowsFlows.native(s, 'native-mcp-app.ps1', Ownership='fixture'), {'ok': True})
            run.assert_called_once()
        self.assertEqual(s.load.call_count, 4)

    def test_observation_keeps_its_existing_bridge_recovery(self):
        s = session()
        s.windows = lambda path: 'C:\\fixture\\' + path.name
        lost = '<3>WSL (1234 - ) ERROR: UtilAcceptVsock:273: accept4 failed 110\n'
        results = [subprocess.CompletedProcess([], 1, '', lost), subprocess.CompletedProcess([], 0, '{}', '')]
        with patch('common.record_bridge_repeat') as repeat, patch('common.time.sleep'), \
                patch('driver_support.subprocess.run', side_effect=results) as run:
            self.assertEqual(WindowsFlows.native(s, 'native-observe.ps1'), {})
            self.assertEqual(run.call_count, 2)
            repeat.assert_called_once()

    def test_staging_binds_the_exact_windows_plan_and_candidate_only_for_this_run(self):
        s = session()
        with patch.object(driver, 'stage', return_value='/owned/manifest') as stage, patch.object(driver, 'dump'):
            driver.Session.stage_fixture(s, 'windows', {})
            options = stage.call_args.kwargs
            self.assertIs(options['extra']['mcpApps'], True)
            self.assertEqual(options['extra']['mcpCases'], CASES)
            self.assertEqual(options['worktree'], s.args.worktree)
            self.assertTrue({'draftProbe', 'pfCase'}.isdisjoint(options['extra']))
            s.cases = ['A1', 'A2']
            driver.Session.stage_fixture(s, 'windows', {})
            options = stage.call_args.kwargs
            self.assertNotIn('worktree', options)
            self.assertTrue({'mcpApps', 'mcpCases'}.isdisjoint(options['extra']))

    def test_incomplete_wrong_surface_or_unapproved_session_never_stages_the_probe(self):
        for mode, changes in [
            ('windows', {'cases': CASES[:-1]}), ('windows', {'flow_name': 'upgrade'}),
            ('wsl', {}), ('windows', {'answers': {'Q0': False}}), ('windows', {'answers': {'Q0': 1}}),
        ]:
            s = session()
            vars(s).update(changes)
            with self.subTest(mode=mode, changes=changes), patch.object(driver, 'stage') as stage:
                with self.assertRaises(ev.Unavailable):
                    driver.Session.stage_fixture(s, mode, {})
                stage.assert_not_called()

    def test_a2_paints_the_owned_pid_before_the_only_uninstrumented_probe(self):
        for rows, port, fixture, allowed in [
            ([VISIBLE], 0, '', True),
            ([], 0, '', False),
            ([dict(VISIBLE, run='32')], 0, '', False),
            ([dict(VISIBLE, visible='false')], 0, '', False),
            ([VISIBLE], 39000, '', False),
            ([VISIBLE], None, '', False),
            ([VISIBLE], 0, 'fixture', False),
        ]:
            s = session()
            probe = Mock()
            s.launch_and_prove.return_value[1]['firstDataPainted'] = rows
            launch = json.dumps({'pid': 31, 'cdpPort': port, 'updateFixture': fixture})
            with self.subTest(rows=rows, port=port, fixture=fixture), \
                    patch.dict(sys.modules, {'mcp_app_probe': SimpleNamespace(run=probe)}), \
                    patch.object(Path, 'read_text', return_value=launch):
                WindowsFlows.fresh_flow(s, None, None)
                s.launch_and_prove.assert_called_once_with('candidate')
                a2 = s.case_result.call_args_list[1]
                self.assertEqual(a2.args[:2], ('A2', 'PASS' if rows == [VISIBLE] else 'FAIL'))
                if allowed:
                    self.assertIs(a2.kwargs['measurement']['instrumented'], False)
                    self.assertEqual([c.args[0] for c in s.run_case.call_args_list], ['MCPAPP'])
                    probe.assert_called_once_with(s)
                else:
                    probe.assert_not_called()

    def test_evidence_requires_native_uninstrumented_predecessors_and_recorded_consent(self):
        report = matrix('fresh', CASES, Q0=True)
        passed = {'surface': 'installed-native'}
        for gate in ('installer', 'native_identity', 'fixture', 'trust_answer'):
            report['gates'][gate] = {'status': 'PASS'}
        ev.record(report, 'A1', 'PASS', ['install.json'], **passed)
        with self.assertRaises(ValueError):
            ev.record(report, 'MCPAPP', 'PASS', ['probe.json'], **passed)
        for instrumented in (True, False):
            ev.record(report, 'A2', 'PASS', ['launch.json'], measurement={'instrumented': instrumented}, **passed)
            if instrumented:
                with self.assertRaises(ValueError):
                    ev.record(report, 'MCPAPP', 'PASS', ['probe.json'], **passed)
        with self.assertRaises(ValueError):
            ev.record(report, 'MCPAPP', 'PASS', ['probe.json'], surface='wsl-artifact')
        report['answers']['Q0'] = False
        with self.assertRaises(ValueError):
            ev.record(report, 'MCPAPP', 'PASS', ['probe.json'], **passed)
        report['answers']['Q0'] = True
        ev.record(report, 'MCPAPP', 'PASS', ['probe.json'], **passed)
        self.assertEqual(report['cases']['MCPAPP']['status'], 'PASS')

    def test_only_the_native_entry_point_receives_the_reviewed_helper_root(self):
        self.assertIn('mcp_app_probe', validate.NATIVE_MODULES)
        self.assertIn('mcp-strings.json', ev.HELPER_DATA)
        def windows(path):
            return "C:\\reviewer's helpers" + ('\\' + path.name if path != driver_support.BASE else '')
        command = driver_support.native_command(windows, 'native-mcp-app.ps1', {'HelperRoot': 'foreign'})
        self.assertIn("-HelperRoot 'C:\\reviewer''s helpers'", command)
        self.assertNotIn('foreign', command)
        self.assertEqual(command.count('-HelperRoot'), 1)
        for name in ('mcp-uia.ps1', 'mcp-msaa.ps1', 'mcp-steps.ps1', 'native-observe.ps1'):
            self.assertNotIn('-HelperRoot', driver_support.native_command(windows, name, {}))
